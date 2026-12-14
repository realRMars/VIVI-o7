//! Run 539 spent 260 ms mirroring 679 slots, then 50 ms on 2144 slots
//! in a window with no new texture staging pages. Keep timings local to one
//! drain. Time actual contention and backoff, and sample one in sixteen
//! valid slots for the rest. A sample can miss a single slow slot.

use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MirrorStats {
    pub contended: u64,
    pub stripe_us: u64,
    pub slept: u64,
    pub sleep_us: u64,
    pub samples: u64,
    pub read_us: u64,
    pub update_us: u64,
}

/// EventMirrors only. Never collapse duplicate handles: a repeated record
/// can cancel a hold, and another writer can change the record between calls.
pub(crate) fn mirror_events(handles: Vec<u64>) -> MirrorStats {
    if !crate::cardzones::times() {
        for handle in handles {
            super::mirror_now(handle);
        }
        return MirrorStats::default();
    }
    let mut timing = Timing::default();
    for handle in handles {
        super::mirror_with(handle, super::host::By::Drain, Some(&mut timing));
    }
    timing.stats()
}

const EVERY: u64 = 16;

#[derive(Default)]
pub(super) struct Timing {
    slots: u64,
    contended: u64,
    stripe: Duration,
    slept: u64,
    sleep: Duration,
    read: Duration,
    update: Duration,
}

impl Timing {
    // Keep sub-microsecond steps until the entire batch has been measured.
    fn stats(self) -> MirrorStats {
        MirrorStats {
            contended: self.contended,
            stripe_us: self.stripe.as_micros() as u64,
            slept: self.slept,
            sleep_us: self.sleep.as_micros() as u64,
            samples: self.slots / EVERY,
            read_us: self.read.as_micros() as u64,
            update_us: self.update.as_micros() as u64,
        }
    }

    pub(super) fn lock<'a>(&mut self, stripe: &'a Mutex<()>) -> MutexGuard<'a, ()> {
        match stripe.try_lock() {
            Ok(g) => g,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => {
                let start = Instant::now();
                let guard = stripe.lock().unwrap_or_else(|e| e.into_inner());
                self.stripe += start.elapsed();
                self.contended += 1;
                guard
            }
        }
    }

    /// Every actual retry sleep, including those inside a timed read.
    pub(super) fn backoff(&mut self, sleep: impl FnOnce()) {
        let start = Instant::now();
        sleep();
        self.sleep += start.elapsed();
        self.slept += 1;
    }

    pub(super) fn sample(&mut self) -> Option<Instant> {
        self.slots += 1;
        self.slots.is_multiple_of(EVERY).then(Instant::now)
    }

    pub(super) fn updating(&mut self, start: Instant) -> Update<'_> {
        let now = Instant::now();
        self.read += now.saturating_duration_since(start);
        Update(&mut self.update, now)
    }
}

/// Includes registry checks, holds and descriptor creation. Finish even
/// on a null view, unchanged record or early return under the slot lock.
pub(super) struct Update<'a>(&'a mut Duration, Instant);

impl Drop for Update<'_> {
    fn drop(&mut self) {
        *self.0 += self.1.elapsed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_samples_and_submicrosecond_steps_belong_to_this_batch_only() {
        let mut timing = Timing::default();
        for i in 1..=47 {
            let sample = timing.sample();
            assert_eq!(sample.is_some(), i == 16 || i == 32);
            if sample.is_some() {
                timing.read += Duration::from_nanos(800);
                timing.update += Duration::from_nanos(1250);
            }
        }
        assert_eq!(timing.stats(), MirrorStats { samples: 2, read_us: 1, update_us: 2, ..Default::default() });
        assert_eq!(Timing::default().stats(), MirrorStats::default());
    }

    #[test]
    fn returning_from_a_sampled_slot_closes_the_update_interval() {
        fn finish(timing: &mut Timing, earlier: Instant) {
            let mut update = timing.updating(earlier);
            // Backdate the guard so the test needs no scheduling delay.
            update.1 = earlier;
        }
        let mut timing = Timing::default();
        let earlier = Instant::now().checked_sub(Duration::from_millis(1)).unwrap();
        finish(&mut timing, earlier);
        let stats = timing.stats();
        assert!(stats.read_us >= 1000 && stats.update_us >= 1000);
        assert_eq!((stats.contended, stats.slept), (0, 0));
    }

    #[test]
    fn clean_slot_lock_and_record_backoff_are_counted_separately() {
        let mut timing = Timing::default();
        let stripe = Mutex::new(());
        let guard = timing.lock(&stripe);
        assert!(matches!(stripe.try_lock(), Err(TryLockError::WouldBlock)));
        let mut retries = 0;
        for _ in 0..3 {
            timing.backoff(|| retries += 1);
        }
        drop(guard);
        assert!(stripe.try_lock().is_ok());
        let stats = timing.stats();
        assert_eq!(retries, 3);
        assert_eq!(stats.slept, 3);
        assert_eq!((stats.contended, stats.stripe_us, stats.samples), (0, 0, 0));
    }
}
