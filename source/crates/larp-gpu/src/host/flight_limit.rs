//! The limit is on host lists held by flights. When a submit reaches it,
//! the next submit must wait, but returning to the caller need not wait.
//! This allows independent recording on the caller while the relay works.
//! Sync submissions still drain the line and the usual read, fence and
//! value dependencies still apply. No additional batch is admitted.
//!
//! One writer adds lists under both Host::submitted and LINE. The relay
//! can only subtract under LINE, after merging and publishing the results.
//! A negative test under the submission lock therefore stays valid until
//! this submitter adds lists. A positive test is rechecked under LINE.

use std::sync::MutexGuard;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use super::{LATE_MOST, Line, WHY_FLIGHT_LIMIT, relay_wait};

static FULL: AtomicBool = AtomicBool::new(false);
static FULL_US: AtomicU64 = AtomicU64::new(0);

/// Called under LINE on every change in the number of outstanding lists.
/// Only timestamp transitions, never individual lists. Draining flights
/// into the relay's hands alone does not free their slots.
pub(super) fn update(line: &mut Line) {
    transition(line, &FULL, &FULL_US);
}

fn transition(line: &mut Line, full: &AtomicBool, elapsed: &AtomicU64) {
    if !has_room(line) {
        if line.full_since.is_none() {
            line.full_since = Some(Instant::now());
            full.store(true, Ordering::Release);
        }
    } else if let Some(start) = line.full_since.take() {
        full.store(false, Ordering::Release);
        elapsed.fetch_add(start.elapsed().as_micros() as u64, Ordering::Relaxed);
    }
}

fn has_room(line: &Line) -> bool {
    line.lists < LATE_MOST
}

/// At the start of asynchronous preparation, including the present copy.
/// The caller retains this lock through insertion in LINE.
pub(super) fn admit(_submitted: &MutexGuard<'_, [u64; 2]>) {
    if FULL.load(Ordering::Acquire) {
        let _zone = crate::submitzones::enter(crate::submitzones::Place::Most);
        relay_wait(WHY_FLIGHT_LIMIT, has_room);
    }
}

/// Wall time at capacity, accounted at the end of each full interval.
/// Unlike the submitter's wait, includes time overlapped by the caller.
pub(super) fn take_full_us() -> u64 {
    FULL_US.swap(0, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{host, line, wait_test_support, LATE_WAITED};
    use crate::queues::GRAPHICS;
    use std::time::Duration;

    #[test]
    fn oversized_batch_remains_full_during_partial_retirement() {
        let mut q = Line::new();
        let flag = AtomicBool::new(false);
        let elapsed = AtomicU64::new(0);
        for count in [0, LATE_MOST - 1, LATE_MOST + 23, LATE_MOST, LATE_MOST - 1, 0, LATE_MOST, 1] {
            q.lists = count;
            transition(&mut q, &flag, &elapsed);
            assert_eq!(flag.load(Ordering::Acquire), count >= LATE_MOST);
            assert_eq!(q.full_since.is_some(), !has_room(&q));
        }
    }

    #[test]
    fn one_pressure_period_is_counted_once_even_when_nobody_waits() {
        let mut q = Line::new();
        let flag = AtomicBool::new(false);
        let elapsed = AtomicU64::new(0);
        q.lists = LATE_MOST;
        transition(&mut q, &flag, &elapsed);
        let since = Instant::now() - Duration::from_millis(32);
        q.full_since = Some(since);
        q.settling = true;
        transition(&mut q, &flag, &elapsed);
        assert_eq!(q.full_since, Some(since));
        assert!(!has_room(&q));
        q.settling = false;
        q.lists = 1;
        transition(&mut q, &flag, &elapsed);
        let total = elapsed.load(Ordering::Relaxed);
        assert!(total >= 32_000);
        transition(&mut q, &flag, &elapsed);
        assert_eq!(elapsed.load(Ordering::Relaxed), total);
        assert!(!flag.load(Ordering::Acquire));
    }

    fn lists(n: usize) -> Vec<crate::list::Detached> {
        let gpu = host().unwrap();
        (0..n).map(|_| {
            let list = gpu.new_list().unwrap();
            list.close();
            crate::list::Detached::empty_for_flight_test(list)
        }).collect()
    }

    #[test]
    #[ignore = "isolated D3D12 host and an idle queue required"]
    fn full_batch_returns_before_landing_and_blocks_the_next_submit() {
        let gpu = host().expect("native D3D12 adapter");
        assert!(super::super::late());
        eprintln!("Adapter {}", wait_test_support::adapter_name(gpu));
        let batch = lists(LATE_MOST);
        let tail = lists(1);
        let gate = wait_test_support::QueueGate::new(gpu, GRAPHICS, Duration::from_secs(2));
        gpu.execute_late(batch, (0..LATE_MOST).collect(), GRAPHICS, [0; 2]);
        assert!(gate.is_closed(), "caller waited for the GPU on return");
        assert!(gpu.submitted.try_lock().is_ok());
        assert_eq!(line().lists, LATE_MOST);
        assert!(FULL.load(Ordering::Acquire));
        let before = wait_test_support::queue_state(gpu, GRAPHICS);
        assert!(before.signalled > before.completed);
        let wait_count = &super::super::LATE_STATS[WHY_FLIGHT_LIMIT];
        let prior = wait_count.load(Ordering::Relaxed);
        std::thread::scope(|scope| {
            let check = scope.spawn(move || {
                let start = Instant::now();
                while wait_count.load(Ordering::Relaxed) == prior {
                    assert!(start.elapsed() < Duration::from_secs(1), "next batch did not stop at capacity");
                    std::thread::yield_now();
                }
                assert_eq!(line().lists, LATE_MOST);
                assert_eq!(before.signalled, wait_test_support::queue_state(gpu, GRAPHICS).signalled);
                assert!(gate.is_closed());
                drop(gate);
            });
            gpu.execute_late(tail, vec![0], GRAPHICS, [0; 2]);
            check.join().unwrap();
        });
        super::super::settle_for_fence();
        assert_eq!(line().lists, 0);
        assert!(!FULL.load(Ordering::Acquire));
        let after = wait_test_support::queue_state(gpu, GRAPHICS);
        assert!(after.completed > before.signalled);
        assert_eq!(after.completed, after.signalled);
        assert!(take_full_us() > 0);
    }

    #[test]
    #[ignore = "controlled gate benchmark on an isolated D3D12 host"]
    fn compare_wait_placement_on_native_queue() {
        let gpu = host().expect("native D3D12 adapter");
        eprintln!("Adapter {}", wait_test_support::adapter_name(gpu));
        let mut samples = [Vec::new(), Vec::new()];
        for i in 0..12 {
            let old = (i / 2 + i) % 2 == 0;
            let batch = lists(LATE_MOST);
            let gate = wait_test_support::QueueGate::new(gpu, GRAPHICS, Duration::from_secs(2));
            LATE_WAITED[WHY_FLIGHT_LIMIT].store(0, Ordering::Relaxed);
            let start = Instant::now();
            let release = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(32));
                drop(gate);
            });
            gpu.execute_late(batch, (0..LATE_MOST).collect(), GRAPHICS, [0; 2]);
            if old {
                // Recreate the previous post-send wait with no competing submitter.
                let lock = gpu.submitted.lock().unwrap();
                admit(&lock);
            }
            // Model a caller with a 12 ms independent interval between submissions.
            std::thread::sleep(Duration::from_millis(12));
            gpu.execute_late(lists(1), vec![0], GRAPHICS, [0; 2]);
            super::super::settle_for_fence();
            let elapsed = start.elapsed().as_micros();
            release.join().unwrap();
            let blocked = LATE_WAITED[WHY_FLIGHT_LIMIT].load(Ordering::Relaxed);
            let full = take_full_us();
            assert_eq!(line().lists, 0);
            eprintln!("trial={i} post_send={old} wall_us={elapsed} blocked_us={blocked} full_us={full}");
            if i >= 2 {
                samples[usize::from(old)].push(elapsed);
            }
        }
        for group in &mut samples {
            group.sort_unstable();
        }
        eprintln!("median_us post_send={} admission={}", samples[1][2], samples[0][2]);
    }
}
