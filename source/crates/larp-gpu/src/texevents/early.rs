//! Let the existing detile worker do a small placement after a successful
//! mip read. This follows LarpCity #2694 and #3092, with no work queue,
//! thread or heap growth. The consumer claims the cell before falling back.
//! A speculative miss cannot become the authoritative allocation failure.

use std::sync::{Mutex, atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed}};

pub(super) const LIMIT: u64 = 1 << 20;
const MAX: usize = 64;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
static LIMITED: AtomicU64 = AtomicU64::new(0);

pub(super) fn report() -> [u64; 4] {
    [HITS.swap(0, Relaxed), MISSES.swap(0, Relaxed), LIMITED.swap(0, Relaxed), LIVE.load(Relaxed) as u64]
}

struct Credit(&'static AtomicUsize);

impl Credit {
    fn take(live: &'static AtomicUsize, max: usize) -> Option<Self> {
        live.fetch_update(Relaxed, Relaxed, |n| (n < max).then_some(n + 1)).ok().map(|_| Self(live))
    }
}

impl Drop for Credit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

#[derive(Default)]
enum Slot<T> {
    #[default]
    Open,
    Prepared(T, Credit),
    Closed,
}

pub(super) struct Early<T>(Mutex<Slot<T>>);

impl<T> Default for Early<T> {
    fn default() -> Self {
        Self(Mutex::new(Slot::Open))
    }
}

impl<T> Early<T> {
    pub(super) fn offer(&self, enough: impl FnOnce() -> bool, make: impl FnOnce() -> Option<T>) {
        self.reserve(&LIVE, MAX, enough, make);
    }

    fn reserve(&self, live: &'static AtomicUsize, max: usize, enough: impl FnOnce() -> bool, make: impl FnOnce() -> Option<T>) {
        // Other detilers never queue behind this one. The first actual
        // consumer can join the one creation already in progress.
        let Ok(mut slot) = self.0.try_lock() else { return };
        if !matches!(*slot, Slot::Open) {
            return;
        }
        *slot = Slot::Closed;
        let Some(credit) = enough().then(|| Credit::take(live, max)).flatten() else {
            LIMITED.fetch_add(1, Relaxed);
            return;
        };
        match make() {
            Some(item) => *slot = Slot::Prepared(item, credit),
            None => { MISSES.fetch_add(1, Relaxed); }
        }
    }

    pub(super) fn claim(&self) -> Option<T> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match std::mem::replace(&mut *slot, Slot::Closed) {
            Slot::Prepared(item, _credit) => {
                HITS.fetch_add(1, Relaxed);
                Some(item)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_and_pressure_leave_the_normal_path_available() {
        static LIVE_TEST: AtomicUsize = AtomicUsize::new(0);
        let a = Early::<u32>::default();
        a.reserve(&LIVE_TEST, 1, || true, || None);
        assert_eq!(a.claim().unwrap_or_else(|| 7), 7);
        let b = Early::<u32>::default();
        b.reserve(&LIVE_TEST, 1, || false, || panic!("below the margin"));
        assert_eq!(b.claim(), None);
        assert_eq!(LIVE_TEST.load(Relaxed), 0);
    }

    #[test]
    fn a_cancelled_change_and_a_claim_both_return_their_credit() {
        static LIVE_TEST: AtomicUsize = AtomicUsize::new(0);
        let a = Early::default();
        a.reserve(&LIVE_TEST, 1, || true, || Some(1));
        let b = Early::<u32>::default();
        b.reserve(&LIVE_TEST, 1, || true, || panic!("full"));
        assert_eq!(LIVE_TEST.load(Relaxed), 1);
        drop(a);
        let c = Early::default();
        c.reserve(&LIVE_TEST, 1, || true, || Some(3));
        assert_eq!(c.claim(), Some(3));
        assert_eq!(c.claim(), None);
        c.reserve(&LIVE_TEST, 1, || true, || panic!("already consumed"));
        assert_eq!(LIVE_TEST.load(Relaxed), 0);
    }

    #[test]
    fn concurrent_offers_cannot_overwrite_a_claim_or_place_twice() {
        static LIVE_TEST: AtomicUsize = AtomicUsize::new(0);
        let a = Early::default();
        let made = AtomicUsize::new(0);
        let start = std::sync::Barrier::new(9);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    a.reserve(&LIVE_TEST, 1, || true, || Some(made.fetch_add(1, Relaxed)));
                });
            }
            start.wait();
        });
        assert_eq!(a.claim(), Some(0));
        assert_eq!(made.load(Relaxed), 1);
        assert_eq!(LIVE_TEST.load(Relaxed), 0);
        let b = Early::<usize>::default();
        assert!(b.claim().is_none());
        b.reserve(&LIVE_TEST, 1, || true, || panic!("consumer won"));
    }
}
