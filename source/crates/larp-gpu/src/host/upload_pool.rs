//! Lists sent ahead of a submission keep their allocator and resources until
//! that submission lands. A burst can leave many more lists than the next
//! few frames use. Release every completed hold independently of list reuse,
//! and keep the spare lists out of subsequent fence scans.

use std::sync::Mutex;

pub(super) struct ListPool<L, H>(Mutex<State<L, H>>);

struct State<L, H> {
    live: Vec<(u64, L, H)>,
    earliest: Option<u64>,
    spare: Vec<L>,
    // The bottom of this stack did not serve a single request in the interval.
    idle: usize,
    last_trim: u64,
}

const TRIM_MS: u64 = 5000;

impl<L, H> ListPool<L, H> {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(State {
            live: Vec::new(), earliest: None, spare: Vec::new(), idle: 0, last_trim: 0,
        }))
    }

    pub(super) fn keep(&self, number: u64, list: L, hold: H) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.earliest = Some(state.earliest.map_or(number, |n| n.min(number)));
        state.live.push((number, list, hold));
    }

    pub(super) fn take(&self, finished: u64) -> Option<L> {
        self.collect(finished, None)
    }

    pub(super) fn sweep(&self, finished: u64, now: u64) {
        let _ = self.collect(finished, Some(now));
    }

    fn collect(&self, finished: u64, sweep: Option<u64>) -> Option<L> {
        // Resetting a lease or releasing a shadow may enter the driver.
        // Drop after unlocking, without an allocation for a single completion.
        let mut first = None;
        let mut rest = Vec::new();
        let mut cold = Vec::new();
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if state.earliest.is_some_and(|n| n <= finished) {
            state.earliest = None;
            let mut i = 0;
            while i < state.live.len() {
                let number = state.live[i].0;
                if number > finished {
                    state.earliest = Some(state.earliest.map_or(number, |n| n.min(number)));
                    i += 1;
                    continue;
                }
                let (_, list, hold) = state.live.swap_remove(i);
                state.spare.push(list);
                if first.is_none() {
                    first = Some(hold);
                } else {
                    rest.push(hold);
                }
            }
        }
        let result = if let Some(now) = sweep {
            if now.saturating_sub(state.last_trim) >= TRIM_MS {
                let idle = state.idle;
                if idle != 0 {
                    cold.extend(state.spare.drain(..idle));
                }
                state.idle = state.spare.len();
                state.last_trim = now;
            }
            None
        } else {
            let list = state.spare.pop();
            state.idle = state.idle.min(state.spare.len());
            list
        };
        drop(state);
        drop((first, rest, cold));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn one_request_releases_all_finished_holds_but_no_later_one() {
        let pool = ListPool::new();
        let earlier = Arc::new(());
        let later = Arc::new(());
        for (n, list) in [(12, 1), (10, 2), (11, 3), (10, 4)] {
            pool.keep(n, list, if n == 10 { earlier.clone() } else { later.clone() });
        }
        assert_eq!(pool.take(9), None);
        assert_eq!(Arc::strong_count(&earlier), 3);
        let first = pool.take(10).unwrap();
        assert_eq!(Arc::strong_count(&earlier), 1);
        assert_eq!(Arc::strong_count(&later), 3);
        let mut ready = [first, pool.take(10).unwrap()];
        ready.sort();
        assert_eq!(ready, [2, 4]);
        assert_eq!(pool.take(10), None);
        assert_eq!(pool.take(11), Some(3));
        assert_eq!(Arc::strong_count(&later), 2);
        assert_eq!(pool.take(12), Some(1));
        assert_eq!(Arc::strong_count(&later), 1);
    }

    #[test]
    fn dormant_pool_retires_holds_and_trims_only_the_unused_bottom() {
        let pool = ListPool::new();
        let hold = Arc::new(());
        for list in 0..8 {
            pool.keep(1, list, hold.clone());
        }
        pool.sweep(1, TRIM_MS);
        assert_eq!(Arc::strong_count(&hold), 1);
        let warm = pool.take(1).unwrap();
        pool.keep(2, warm, hold.clone());
        pool.keep(3, 9, hold.clone());
        pool.sweep(2, 2 * TRIM_MS);
        assert_eq!(Arc::strong_count(&hold), 2);
        assert_eq!(pool.take(2), Some(warm));
        assert_eq!(pool.take(2), None);
        assert_eq!(pool.take(3), Some(9));
    }

    #[test]
    fn release_can_reenter_the_pool() {
        struct Probe<'a>(&'a ListPool<u32, Probe<'a>>);
        impl Drop for Probe<'_> {
            fn drop(&mut self) {
                assert!(self.0.0.try_lock().is_ok());
            }
        }
        static POOL: ListPool<u32, Probe<'static>> = ListPool::new();
        POOL.keep(1, 1, Probe(&POOL));
        assert_eq!(POOL.take(1), Some(1));
    }
}
