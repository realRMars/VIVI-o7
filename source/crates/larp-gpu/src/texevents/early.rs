//! Let the existing detile worker do a small placement after a successful
//! mip read. This follows LarpCity #2694 and #3092, with no work queue,
//! thread or heap growth. The consumer claims the cell before falling back.
//! A speculative miss cannot become the authoritative allocation failure.

use std::sync::{Mutex, atomic::{AtomicU64, Ordering::Relaxed}};

pub(super) const LIMIT: u64 = 1 << 20;
// Run 535 deferred 65,275 early placements at the 64-entry limit.
// Charge the worst case while a driver call is in progress. Once the
// placement size is known, a small texture can give back unused bytes.
// Only the leading change's last outstanding read can use that space
// beyond 64 entries. Never grow a heap or exceed the old 64 MiB ceiling.
const MAX: u64 = 64;
// The head change's last read can place many small textures before
// the next drain. Bound the object count independently of the bytes.
// Non-final reads cannot consume these additional slots.
const READY_FACTOR: u64 = 3;
// Run 550's last 13 windows had no prepared hits. Under pressure only
// the final read can try a small placement in an existing heap, once.
// These four tickets are a subset of the existing entry and byte caps.
// Each held credit uses [pressure:16 | entries:16 | bytes:32].
const ENTRY: u64 = 1 << 32;
const PRESSURE: u64 = 1 << 48;
const MAX_PRESSURE: u64 = 4;
const SMALL: u64 = 128 << 10;
const ROOM: u64 = 128 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Room {
    Normal,
    Final,
    Full,
}

pub(super) fn room(used: u64, target: u64, budget: u64) -> Room {
    if budget.saturating_sub(used) < ROOM {
        Room::Full
    } else if used < target {
        Room::Normal
    } else {
        Room::Final
    }
}

static FINAL_HITS: AtomicU64 = AtomicU64::new(0);
static FINAL_MISSES: AtomicU64 = AtomicU64::new(0);
static FINAL_LIMITED: AtomicU64 = AtomicU64::new(0);

pub(super) fn final_report() -> [u64; 3] {
    [FINAL_HITS.swap(0, Relaxed), FINAL_MISSES.swap(0, Relaxed), FINAL_LIMITED.swap(0, Relaxed)]
}

static LIVE: AtomicU64 = AtomicU64::new(0);
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
static BUDGET: AtomicU64 = AtomicU64::new(0);
static UNAVAILABLE: AtomicU64 = AtomicU64::new(0);
static CAPACITY: AtomicU64 = AtomicU64::new(0);
static EXTRA: AtomicU64 = AtomicU64::new(0);
static RETRIED: AtomicU64 = AtomicU64::new(0);

pub(super) fn report() -> [u64; 9] {
    let live = LIVE.load(Relaxed);
    [
        HITS.swap(0, Relaxed), MISSES.swap(0, Relaxed),
        BUDGET.swap(0, Relaxed), CAPACITY.swap(0, Relaxed),
        live % PRESSURE / ENTRY, live % ENTRY, UNAVAILABLE.swap(0, Relaxed),
        EXTRA.swap(0, Relaxed), RETRIED.swap(0, Relaxed),
    ]
}

// One atomic ticket covers both limits. The mutex on each Early cell
// publishes the resource. This word only accounts for capacity.
struct Credit {
    live: &'static AtomicU64,
    held: u64,
}

impl Credit {
    fn take(live: &'static AtomicU64, max: u64, ready: bool, pressure: bool) -> Option<(Self, bool)> {
        let slots = if ready { max * READY_FACTOR } else { max };
        let held = ENTRY + LIMIT + if pressure { PRESSURE } else { 0 };
        let before = live.fetch_update(Relaxed, Relaxed, |v| {
            (v % PRESSURE / ENTRY < slots && v % ENTRY <= (max - 1) * LIMIT
                && (!pressure || v / PRESSURE < MAX_PRESSURE)).then_some(v + held)
        }).ok()?;
        Some((Self { live, held }, before % PRESSURE / ENTRY >= max))
    }

    fn placed(&mut self, bytes: u64) {
        let reserved = self.held % ENTRY;
        if bytes > 0 && bytes < reserved {
            self.live.fetch_sub(reserved - bytes, Relaxed);
            self.held -= reserved - bytes;
        }
    }
}

impl Drop for Credit {
    fn drop(&mut self) {
        self.live.fetch_sub(self.held, Relaxed);
    }
}

#[derive(Default)]
enum Slot<T> {
    #[default]
    Open,
    Deferred,
    FinalOnly,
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
    pub(super) fn offer(&self, ready: bool, enough: impl FnOnce() -> Option<Room>, make: impl FnOnce(u64) -> Option<(T, u64)>) {
        self.reserve(&LIVE, MAX, ready, enough, make);
    }

    fn reserve(&self, live: &'static AtomicU64, max: u64, ready: bool, enough: impl FnOnce() -> Option<Room>, make: impl FnOnce(u64) -> Option<(T, u64)>) {
        let Ok(mut slot) = self.0.try_lock() else { return };
        let retry = match *slot {
            Slot::Open => false,
            Slot::Deferred => true,
            Slot::FinalOnly if ready => true,
            _ => return,
        };
        // Once pressure defers a read, other non-final offers return above,
        // without even reading the budget. The last read can try just once.
        let last_chance = matches!(*slot, Slot::FinalOnly);
        let pressure = match enough() {
            None => {
                *slot = if last_chance { Slot::Closed } else { Slot::Deferred };
                UNAVAILABLE.fetch_add(1, Relaxed);
                return;
            }
            Some(Room::Full) => {
                *slot = Slot::Closed;
                BUDGET.fetch_add(1, Relaxed);
                return;
            }
            Some(Room::Final) if !ready => {
                *slot = Slot::FinalOnly;
                BUDGET.fetch_add(1, Relaxed);
                return;
            }
            Some(Room::Final) => true,
            Some(Room::Normal) => last_chance,
        };
        let Some((mut credit, extra)) = Credit::take(live, max, ready, pressure) else {
            *slot = if pressure { Slot::Closed } else { Slot::Deferred };
            if pressure { FINAL_LIMITED.fetch_add(1, Relaxed); }
            CAPACITY.fetch_add(1, Relaxed);
            return;
        };
        *slot = Slot::Closed;
        let limit = if pressure { SMALL } else { LIMIT };
        match make(limit) {
            Some((item, bytes)) if !pressure || (1..=limit).contains(&bytes) => {
                credit.placed(bytes);
                *slot = Slot::Prepared(item, credit);
                if extra { EXTRA.fetch_add(1, Relaxed); }
                if retry { RETRIED.fetch_add(1, Relaxed); }
            }
            _ => {
                MISSES.fetch_add(1, Relaxed);
                if pressure { FINAL_MISSES.fetch_add(1, Relaxed); }
            }
        }
    }

    pub(super) fn claim(&self) -> Option<T> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match std::mem::replace(&mut *slot, Slot::Closed) {
            Slot::Prepared(item, credit) => {
                if credit.held >= PRESSURE { FINAL_HITS.fetch_add(1, Relaxed); }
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
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn the_last_read_needs_a_known_margin_and_only_one_attempt() {
        static POOL: AtomicU64 = AtomicU64::new(0);
        assert_eq!(room(10, 11, ROOM + 10), Room::Normal);
        assert_eq!(room(10, 10, ROOM + 10), Room::Final);
        assert_eq!(room(11, 10, ROOM + 10), Room::Full);
        assert_eq!(room(12, 10, 11), Room::Full);

        for final_room in [None, Some(Room::Full), Some(Room::Final), Some(Room::Normal)] {
            let cell = Early::<u32>::default();
            cell.reserve(&POOL, MAX, false, || Some(Room::Final), |_| panic!("non-final"));
            cell.reserve(&POOL, MAX, false, || panic!("repeat probe"), |_| panic!("repeat offer"));
            let mut called = false;
            cell.reserve(&POOL, MAX, true, || final_room, |limit| {
                called = true;
                assert_eq!(limit, 128 << 10);
                None
            });
            assert_eq!(called, matches!(final_room, Some(Room::Final | Room::Normal)));
            cell.reserve(&POOL, MAX, true, || panic!("closed"), |_| panic!("repeated retry"));
            assert_eq!(cell.claim(), None);
            assert_eq!(POOL.load(Relaxed), 0);
        }
    }

    #[test]
    fn four_pressure_placements_share_the_entry_and_byte_caps() {
        static POOL: AtomicU64 = AtomicU64::new(0);
        let cells: Vec<_> = (0..6).map(|_| Early::default()).collect();
        for cell in &cells[..4] {
            cell.reserve(&POOL, MAX, true, || Some(Room::Final), |limit| Some((7, limit)));
        }
        assert_eq!(POOL.load(Relaxed), 4 * (PRESSURE + ENTRY + SMALL));
        cells[4].reserve(&POOL, MAX, true, || Some(Room::Final), |_| panic!("fifth candidate"));
        assert_eq!(cells[0].claim(), Some(7));
        cells[4].reserve(&POOL, MAX, true, || panic!("closed"), |_| panic!("retry"));
        cells[5].reserve(&POOL, MAX, true, || Some(Room::Final), |_| Some((8, 4096)));
        assert_eq!(POOL.load(Relaxed), 4 * (PRESSURE + ENTRY) + 3 * SMALL + 4096);
        drop(cells);
        assert_eq!(POOL.load(Relaxed), 0);
        for capped in [MAX * LIMIT, MAX * READY_FACTOR * ENTRY] {
            POOL.store(capped, Relaxed);
            let blocked = Early::<u32>::default();
            blocked.reserve(&POOL, MAX, true, || Some(Room::Final), |_| panic!("global limit"));
            assert_eq!(blocked.claim(), None);
            assert_eq!(POOL.swap(0, Relaxed), capped);
        }
    }

    #[test]
    fn invalid_pressure_sizes_are_discarded_and_the_consumer_can_fall_back() {
        static POOL: AtomicU64 = AtomicU64::new(0);
        for size in [0, SMALL + 1, u64::MAX] {
            let cell = Early::default();
            cell.reserve(&POOL, MAX, true, || Some(Room::Final), |_| Some((42, size)));
            assert_eq!(cell.claim(), None);
            assert_eq!(POOL.load(Relaxed), 0);
        }
    }

    #[test]
    fn concurrent_final_attempts_reserve_before_placement() {
        static POOL: AtomicU64 = AtomicU64::new(0);
        let cells: Vec<_> = (0..16).map(|_| Early::default()).collect();
        let made = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for cell in &cells {
                let made = &made;
                scope.spawn(move || {
                    cell.reserve(&POOL, MAX, true, || Some(Room::Final), |limit| {
                        assert!((1..=4).contains(&(POOL.load(Relaxed) / PRESSURE)));
                        Some((made.fetch_add(1, Relaxed), limit))
                    });
                });
            }
        });
        assert_eq!(made.load(Relaxed), 4);
        assert_eq!(cells.iter().filter_map(Early::claim).count(), 4);
        assert_eq!(POOL.load(Relaxed), 0);
    }

    #[test]
    fn failure_and_pressure_leave_the_normal_path_available() {
        static LIVE_TEST: AtomicU64 = AtomicU64::new(0);
        let a = Early::<u32>::default();
        a.reserve(&LIVE_TEST, 1, false, || Some(Room::Normal), |_| None);
        assert_eq!(a.claim().unwrap_or_else(|| 7), 7);
        let b = Early::<u32>::default();
        b.reserve(&LIVE_TEST, 1, false, || Some(Room::Full), |_| panic!("below the margin"));
        assert_eq!(b.claim(), None);
        assert_eq!(LIVE_TEST.load(Relaxed), 0);
    }

    #[test]
    fn a_cancelled_change_and_a_claim_both_return_their_credit() {
        static LIVE_TEST: AtomicU64 = AtomicU64::new(0);
        let a = Early::default();
        a.reserve(&LIVE_TEST, 1, false, || Some(Room::Normal), |_| Some((1, 4096)));
        let b = Early::<u32>::default();
        b.reserve(&LIVE_TEST, 1, false, || Some(Room::Normal), |_| panic!("full"));
        assert_eq!(LIVE_TEST.load(Relaxed), ENTRY + 4096);
        drop(a);
        let c = Early::default();
        c.reserve(&LIVE_TEST, 1, false, || Some(Room::Normal), |_| Some((3, 4096)));
        assert_eq!(c.claim(), Some(3));
        assert_eq!(c.claim(), None);
        c.reserve(&LIVE_TEST, 1, false, || Some(Room::Normal), |_| panic!("already consumed"));
        assert_eq!(LIVE_TEST.load(Relaxed), 0);
    }

    #[test]
    fn a_later_read_can_retry_a_temporary_refusal_but_never_after_claim() {
        static POOL: AtomicU64 = AtomicU64::new(0);
        let busy = Early::default();
        busy.reserve(&POOL, 1, false, || Some(Room::Normal), |_| Some((9, 4096)));
        let waiting = Early::<u32>::default();
        let claimed = Early::<u32>::default();
        for cell in [&waiting, &claimed] {
            cell.reserve(&POOL, 1, false, || Some(Room::Normal), |_| panic!("full"));
        }
        assert_eq!(claimed.claim(), None);
        drop(busy);
        claimed.reserve(&POOL, 1, true, || Some(Room::Normal), |_| panic!("consumed"));
        waiting.reserve(&POOL, 1, true, || None, |_| panic!("no budget sample"));
        waiting.reserve(&POOL, 1, true, || Some(Room::Normal), |_| Some((27, 4096)));
        assert_eq!(waiting.claim(), Some(27));
        assert_eq!(POOL.load(Relaxed), 0);
        for pressure in [Room::Normal, Room::Full] {
            let closed = Early::<u32>::default();
            closed.reserve(&POOL, 1, false, || Some(pressure), |_| None);
            closed.reserve(&POOL, 1, true, || Some(Room::Normal), |_| panic!("permanent refusal"));
        }
        assert_eq!(POOL.load(Relaxed), 0);
    }

    #[test]
    fn only_ready_changes_can_spend_returned_capacity_and_never_more_than_64_mib() {
        static POOL: AtomicU64 = AtomicU64::new(0);
        let mut held: Vec<_> = (0..64).map(|_| Credit::take(&POOL, MAX, false, false).unwrap().0).collect();
        assert!(Credit::take(&POOL, MAX, true, false).is_none());
        held[0].placed(0);
        held[1].placed(u64::MAX);
        assert_eq!(POOL.load(Relaxed), 64 * (ENTRY + LIMIT));
        held[0].placed(LIMIT / 2);
        assert!(Credit::take(&POOL, MAX, true, false).is_none());
        held[1].placed(LIMIT / 2);
        assert!(Credit::take(&POOL, MAX, false, false).is_none());
        let (extra, used_extra) = Credit::take(&POOL, MAX, true, false).unwrap();
        assert!(used_extra);
        assert_eq!(POOL.load(Relaxed), 65 * ENTRY + 64 * LIMIT);
        assert!(Credit::take(&POOL, MAX, true, false).is_none());
        drop(extra);
        drop(held);
        assert_eq!(POOL.load(Relaxed), 0);
    }

    #[test]
    fn priority_burst_preserves_the_ordinary_limit_and_reuses_released_credits() {
        static POOL: AtomicU64 = AtomicU64::new(0);
        let mut held = Vec::new();
        for i in 0..192 {
            if i >= 64 { assert!(Credit::take(&POOL, MAX, false, false).is_none()); }
            let (mut ticket, priority) = Credit::take(&POOL, MAX, true, false).unwrap();
            assert_eq!(priority, i >= 64);
            ticket.placed(16 * 1024);
            held.push(ticket);
        }
        assert!(Credit::take(&POOL, MAX, true, false).is_none());
        drop(held.pop());
        assert!(Credit::take(&POOL, MAX, false, false).is_none());
        assert!(Credit::take(&POOL, MAX, true, false).is_some());
        drop(held);
        assert_eq!(POOL.load(Relaxed), 0);
    }

    #[test]
    fn overlapping_readers_cannot_overbook_or_leak_small_placements() {
        static POOL: AtomicU64 = AtomicU64::new(0);
        let start = std::sync::Barrier::new(8);
        let made = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let cells: Vec<_> = (0..32).map(|_| Early::default()).collect();
                    start.wait();
                    for cell in &cells {
                        cell.reserve(&POOL, MAX, true, || Some(Room::Normal), |_| {
                            made.fetch_add(1, Relaxed);
                            Some((1, 4096))
                        });
                    }
                    start.wait();
                    assert_eq!(POOL.load(Relaxed), 192 * (ENTRY + 4096));
                    start.wait();
                    for cell in cells.iter().step_by(2) {
                        let _ = cell.claim();
                    }
                });
            }
        });
        assert_eq!(made.load(Relaxed), 192);
        assert_eq!(POOL.load(Relaxed), 0);
    }

    #[test]
    fn concurrent_offers_cannot_overwrite_a_claim_or_place_twice() {
        static LIVE_TEST: AtomicU64 = AtomicU64::new(0);
        let a = Early::default();
        let made = AtomicUsize::new(0);
        let start = std::sync::Barrier::new(9);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    a.reserve(&LIVE_TEST, 1, false, || Some(Room::Normal), |_| Some((made.fetch_add(1, Relaxed), 4096)));
                });
            }
            start.wait();
        });
        assert_eq!(a.claim(), Some(0));
        assert_eq!(made.load(Relaxed), 1);
        assert_eq!(LIVE_TEST.load(Relaxed), 0);
        let b = Early::<usize>::default();
        assert!(b.claim().is_none());
        b.reserve(&LIVE_TEST, 1, false, || Some(Room::Normal), |_| panic!("consumer won"));
    }
}
