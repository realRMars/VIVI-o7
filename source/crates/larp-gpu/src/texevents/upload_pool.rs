//! Texture staging has one active and one previous mapping. Contending
//! callers can also use one parked mapping before a bounded allocation.
//! Every writer, pending upload, unsent CPU image and retirement batch owns
//! the same Arc for a mapping. Only exclusive ownership allows a rewind.
//! The queue serialises cuts, never the work that fills or consumes one.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::ThreadId;

use super::ARENA;

/// Run 539 needed 35 dedicated cuts (31.6 MiB) in one interval. Three
/// previous pages had been trimmed in the preceding 30 seconds.
const PARK_MS: u64 = 30_000;

/// Keep at most one backup for a slow shared allocation. Run 534 saw
/// nine bypasses and nine unused mappings in one interval. Waiting is
/// restricted to workers. Never hold this mutex or QUEUE in the driver.
pub(super) struct Creation {
    state: Mutex<Creators>,
    ready: Condvar,
}

struct Creators {
    owners: [Option<ThreadId>; 2],
    epoch: u64,
}

pub(super) struct Claim<'a> {
    gate: &'a Creation,
    slot: Option<usize>,
    pub joined: bool,
    pub bypass: bool,
    pub backup: bool,
    pub rescue: bool,
}

impl Claim<'_> {
    /// Only slot zero may create a shared arena. Its successor may do so
    /// even if the first backup is still in the driver. Looking at the
    /// joined flag alone would starve growth under sustained contention.
    pub fn bounded(&self) -> bool {
        self.slot != Some(0)
    }
}

impl Creation {
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(Creators { owners: [None; 2], epoch: 0 }),
            ready: Condvar::new(),
        }
    }

    /// Recheck admission and available cuts after every claim. If both
    /// makers are still busy after a second grace period, ask for just
    /// the requested bytes. No worker depends on a driver call returning.
    pub fn claim(&self, can_wait: bool) -> Claim<'_> {
        self.claim_for(can_wait, std::time::Duration::from_millis(4))
    }

    fn claim_for(&self, can_wait: bool, limit: std::time::Duration) -> Claim<'_> {
        let id = std::thread::current().id();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let occupied = state.owners.iter().any(Option::is_some);
        if occupied && (!can_wait || state.owners.contains(&Some(id))) {
            return Claim { gate: self, slot: None, joined: false, bypass: true, backup: false, rescue: false };
        }
        // A backup can only return its own cut. Waiting for it to
        // publish a shared page when slot zero is free wastes 4 ms.
        let joined = state.owners[0].is_some();
        if joined {
            let epoch = state.epoch;
            let start = std::time::Instant::now();
            (state, _) = self.ready.wait_timeout_while(state, limit, |s| s.epoch == epoch)
                .unwrap_or_else(|e| e.into_inner());
            if state.epoch == epoch && state.owners.iter().all(Option::is_some) {
                let left = limit.saturating_mul(2).saturating_sub(start.elapsed());
                (state, _) = self.ready.wait_timeout_while(state, left, |s| s.epoch == epoch)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }
        let slot = state.owners.iter().position(Option::is_none);
        let backup = slot.is_some() && state.owners.iter().any(Option::is_some);
        if let Some(i) = slot {
            state.owners[i] = Some(id);
        }
        Claim { gate: self, slot, joined, bypass: false, backup, rescue: slot.is_none() }
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        // Slotless callers cannot publish a shared page or free a slot.
        if self.rescue || self.bypass {
            return;
        }
        let mut state = self.gate.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = self.slot {
            state.owners[i] = None;
        }
        state.epoch = state.epoch.wrapping_add(1);
        drop(state);
        self.gate.ready.notify_all();
    }
}

pub(super) struct Arena<T> {
    pub buffer: Arc<T>,
    pub data: *mut u8,
    pub used: u64,
}

#[derive(Default)]
pub(super) struct Creations {
    count: u64,
    total: u64,
    peak: u64,
    place: u64,
    map: u64,
    committed: u64,
}

impl Creations {
    pub fn record(&mut self, us: u64, timing: &super::UploadTiming) {
        self.count += 1;
        self.total = self.total.saturating_add(us);
        self.peak = self.peak.max(us);
        self.place = self.place.saturating_add(timing.place_us);
        self.map = self.map.saturating_add(timing.map_us);
        self.committed += u64::from(timing.committed);
    }
}

impl std::fmt::Display for Creations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "count {} total {} max {} place {} map {} committed {}",
            self.count, self.total, self.peak, self.place, self.map, self.committed)
    }
}

#[derive(Default)]
pub(super) struct Counts {
    pub installed: u64,
    pub reused: u64,
    pub raced: u64,
    pub trimmed: u64,
    pub dedicated: u64,
    pub create_us: u64,
    pub longest_us: u64,
    pub joined: u64,
    pub saved: u64,
    pub bypass: u64,
    pub wait_us: u64,
    pub backup: u64,
    pub rescue: u64,
    pub rescue_bytes: u64,
    pub tail: u64,
    pub hits: u64,
    pub hit_bytes: u64,
    pub parked: u64,
    pub expired: u64,
    pub shared: Creations,
    pub own: Creations,
    pub fallback: Creations,
    pub slowest: Option<super::SlowUpload>,
}

pub(super) struct Pool<T> {
    current: Option<Arena<T>>,
    previous: Option<Arena<T>>,
    parked: Option<(Arena<T>, u64)>,
    cold: bool,
    pub counts: Counts,
}

impl<T> Default for Pool<T> {
    fn default() -> Self {
        Self { current: None, previous: None, parked: None, cold: false, counts: Counts::default() }
    }
}

impl<T> Pool<T> {
    /// A spare (unused creation or displaced mapping) is dropped by the
    /// caller outside QUEUE. A request without a creation never evicts.
    pub fn reserve(&mut self, len: u64, made: Option<Arena<T>>) -> Option<(&Arena<T>, Option<Arena<T>>)> {
        let limit = ARENA.checked_sub(len)?;
        let mut spare = made;
        if self.current.as_ref().is_none_or(|a| a.used > limit) {
            if self.current.as_mut().is_some_and(|a| Arc::get_mut(&mut a.buffer).is_some()) {
                self.counts.reused += 1;
            } else if self.previous.as_mut().is_some_and(|a| Arc::get_mut(&mut a.buffer).is_some()) {
                std::mem::swap(&mut self.previous, &mut self.current);
                self.cold = false;
                self.counts.reused += 1;
            } else if self.previous.as_ref().is_some_and(|a| a.used <= limit) {
                // Existing readers preclude a rewind, but no cut ever
                // reached this aligned tail. Append under QUEUE as usual.
                let arena = self.previous.as_mut()?;
                arena.used += len;
                self.cold = false;
                self.counts.tail += 1;
                self.counts.raced += u64::from(spare.is_some());
                return Some((arena, spare));
            } else {
                let fresh = spare.take()?;
                let old = self.current.replace(fresh);
                let displaced = std::mem::replace(&mut self.previous, old);
                self.cold = false;
                self.counts.installed += 1;
                let arena = self.current.as_mut()?;
                arena.used = len;
                return Some((arena, displaced));
            }
            self.current.as_mut()?.used = 0;
        }
        self.counts.raced += u64::from(spare.is_some());
        let arena = self.current.as_mut()?;
        // Either used <= ARENA - len, or the exclusive mapping was rewound.
        arena.used += len;
        Some((arena, spare))
    }

    /// The previous mapping leaves ordinary rotation after a full sweep
    /// interval without use. Outstanding slices keep their own references.
    pub fn trim(&mut self) -> Option<Arena<T>> {
        if self.cold && self.previous.is_some() {
            self.counts.trimmed += 1;
            return self.previous.take();
        }
        self.cold = true;
        None
    }

    /// Never allocate to fill this slot. Only keep an idle mapping. A
    /// displaced page still in use leaves QUEUE in the caller's hands.
    pub fn park(&mut self, mut page: Arena<T>, now: u64) -> Option<Arena<T>> {
        if self.parked.is_some() || Arc::get_mut(&mut page.buffer).is_none() {
            return Some(page);
        }
        page.used = 0;
        self.parked = Some((page, now));
        self.counts.parked += 1;
        None
    }

    /// Only after a contending caller's normal retry. Existing cuts may
    /// still be read by the GPU. Only exclusive ownership permits rewind.
    pub fn rescue(&mut self, len: u64, now: u64) -> Option<&Arena<T>> {
        let (page, last) = self.parked.as_mut()?;
        if now.saturating_sub(*last) >= PARK_MS || len == 0 || len > super::OWN_UPLOAD {
            return None;
        }
        if page.used > ARENA - len {
            Arc::get_mut(&mut page.buffer)?;
            page.used = 0;
        }
        page.used += len;
        *last = now;
        self.counts.hits += 1;
        self.counts.hit_bytes += len;
        Some(page)
    }

    /// Both evictions return to the caller for release outside QUEUE.
    pub fn sweep(&mut self, now: u64, pressure: bool) -> (Option<Arena<T>>, Option<Arena<T>>) {
        let expired = if self.parked.as_ref().is_some_and(|(_, last)| pressure || now.saturating_sub(*last) >= PARK_MS) {
            self.counts.expired += 1;
            self.parked.take().map(|(page, _)| page)
        } else {
            None
        };
        let trimmed = self.trim().and_then(|page| if pressure { Some(page) } else { self.park(page, now) });
        (expired, trimmed)
    }

    pub fn parked(&self) -> u64 {
        u64::from(self.parked.is_some())
    }

    pub fn retained(&self) -> u64 {
        u64::from(self.current.is_some()) + u64::from(self.previous.is_some()) + self.parked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arena(id: usize) -> Arena<usize> {
        Arena { buffer: Arc::new(id), data: std::ptr::null_mut(), used: 0 }
    }

    #[test]
    fn parked_page_has_its_own_tail_and_cannot_rewind_until_retired() {
        let mut pool = Pool::default();
        let held = pool.reserve(ARENA, Some(arena(1))).unwrap().0.buffer.clone();
        let hot = pool.reserve(ARENA, Some(arena(2))).unwrap().0.buffer.clone();
        drop(held);
        assert!(matches!(pool.sweep(10, false), (None, None)));
        assert!(matches!(pool.sweep(20, false), (None, None)));
        assert_eq!(pool.parked(), 1);
        assert!(pool.reserve(512, None).is_none());
        let next = pool.reserve(ARENA, Some(arena(3))).unwrap().0.buffer.clone();
        assert_eq!(pool.retained(), 3);
        assert_eq!(*pool.park(arena(4), 40).unwrap().buffer, 4);
        assert!(pool.rescue(super::super::OWN_UPLOAD + 512, 50).is_none());
        let mut readers = Vec::new();
        for i in 1..=4 {
            let cut = pool.rescue(ARENA / 4, 60).unwrap();
            assert_eq!((*cut.buffer, cut.used), (1, i * ARENA / 4));
            readers.push(cut.buffer.clone());
        }
        assert!(pool.rescue(512, 61).is_none());
        readers.truncate(1);
        assert!(pool.rescue(512, 62).is_none());
        drop(readers);
        assert_eq!(pool.rescue(512, 63).unwrap().used, 512);
        assert_eq!((pool.counts.hits, pool.counts.hit_bytes), (5, ARENA + 512));
        assert_eq!((*hot, *next), (2, 3));
    }

    #[test]
    fn expired_and_busy_mappings_leave_the_lock_with_the_caller() {
        let mut pool = Pool::default();
        let busy = arena(1);
        let reader = busy.buffer.clone();
        assert_eq!(*pool.park(busy, 0).unwrap().buffer, 1);
        assert_eq!(Arc::strong_count(&reader), 1);
        assert!(pool.park(arena(2), 0).is_none());
        let flight = pool.rescue(512, PARK_MS - 1).unwrap().buffer.clone();
        assert!(pool.sweep(PARK_MS, false).0.is_none());
        assert!(pool.rescue(512, 2 * PARK_MS - 1).is_none());
        let expired = pool.sweep(2 * PARK_MS - 1, false).0.unwrap();
        assert!(Arc::ptr_eq(&flight, &expired.buffer));
        assert_eq!((pool.parked(), pool.counts.expired), (0, 1));
        assert!(pool.park(arena(3), 2 * PARK_MS).is_none());
        assert_eq!(*pool.sweep(2 * PARK_MS, true).0.unwrap().buffer, 3);
        assert_eq!(pool.retained(), 0);
    }

    #[test]
    fn upload_timings_distinguish_sums_peaks_and_commitments() {
        let mut stats = Creations::default();
        stats.record(123, &super::super::UploadTiming { place_us: 120, map_us: 2, committed: true, ..Default::default() });
        stats.record(17, &super::super::UploadTiming { place_us: 5, map_us: 11, ..Default::default() });
        assert_eq!(stats.to_string(), "count 2 total 140 max 123 place 125 map 13 committed 1");
    }

    #[test]
    fn a_full_mapping_is_rewound_only_after_the_last_reader() {
        let mut pool = Pool::default();
        let (a, _) = pool.reserve(ARENA, Some(arena(1))).unwrap();
        let write = a.buffer.clone();
        let queued = write.clone();
        let unsent = write.clone();
        let retirement = write.clone();
        for owner in [write, queued, unsent, retirement] {
            assert!(pool.reserve(512, None).is_none());
            drop(owner);
        }
        let (reused, spare) = pool.reserve(512, None).unwrap();
        assert_eq!((*reused.buffer, reused.used), (1, 512));
        assert!(spare.is_none());
        assert_eq!((pool.counts.installed, pool.counts.reused), (1, 1));
    }

    #[test]
    fn alternate_retired_mapping_beats_new_allocation_and_returns_the_spare() {
        let mut pool = Pool::default();
        let a = pool.reserve(ARENA, Some(arena(1))).unwrap().0.buffer.clone();
        let b = pool.reserve(ARENA, Some(arena(2))).unwrap().0.buffer.clone();
        assert!(pool.reserve(512, None).is_none());
        drop(a);
        let (page, spare) = pool.reserve(512, Some(arena(3))).unwrap();
        assert_eq!((*page.buffer, page.used), (1, 512));
        assert_eq!(*spare.unwrap().buffer, 3);
        assert_eq!((pool.counts.raced, pool.counts.reused), (1, 1));
        assert!(pool.trim().is_none());
        assert_eq!(*pool.trim().unwrap().buffer, 2);
        assert_eq!(Arc::strong_count(&b), 1);
        assert_eq!(pool.retained(), 1);
    }

    #[test]
    fn previous_tail_can_be_filled_while_both_mappings_are_in_flight() {
        let mut pool = Pool::default();
        let tail = 64 << 10;
        let a = pool.reserve(ARENA - tail, Some(arena(1))).unwrap().0.buffer.clone();
        let b = pool.reserve(2 * tail, Some(arena(2))).unwrap().0.buffer.clone();
        pool.reserve(ARENA - 2 * tail, None).unwrap();
        assert!(pool.trim().is_none());
        assert!(pool.reserve(tail + 512, None).is_none());
        let (page, spare) = pool.reserve(tail, Some(arena(3))).unwrap();
        assert!(Arc::ptr_eq(&page.buffer, &a));
        assert_eq!(page.used - tail, ARENA - tail);
        assert_eq!(*spare.unwrap().buffer, 3);
        assert_eq!((pool.counts.tail, pool.counts.raced, pool.counts.reused), (1, 1, 0));
        assert!(pool.trim().is_none());
        assert!(pool.reserve(512, None).is_none());
        drop(b);
        assert_eq!(*pool.reserve(512, None).unwrap().0.buffer, 2);
        assert_eq!(pool.retained(), 2);
    }

    #[test]
    fn busy_evictions_stay_alive_and_cuts_never_overlap() {
        let mut pool = Pool::default();
        let mut held = Vec::new();
        for id in 1..=6 {
            let first = pool.reserve(512, Some(arena(id))).unwrap().0;
            assert_eq!(*first.buffer, id);
            held.push(first.buffer.clone());
            let rest = pool.reserve(ARENA - 512, None).unwrap().0;
            assert_eq!((*rest.buffer, rest.used), (id, ARENA));
            assert!(pool.reserve(512, None).is_none());
            assert!(pool.retained() <= 2);
        }
        assert!(pool.reserve(ARENA + 1, None).is_none());
        for (i, entry) in held.iter().enumerate() {
            assert_eq!(**entry, i + 1);
        }
    }
}

#[cfg(test)]
mod creation_tests {
    use super::Creation;
    use std::sync::{Barrier, Mutex};
    use std::thread;

    #[test]
    fn simultaneous_misses_can_share_one_creation() {
        let gate = Creation::new();
        let missed = Barrier::new(8);
        let available = Mutex::new(0);
        let made = Mutex::new(0);
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let empty = *available.lock().unwrap() == 0;
                    missed.wait();
                    assert!(empty);
                    let claim = gate.claim_for(true, std::time::Duration::from_secs(5));
                    assert!(!claim.bypass);
                    // Mirror a cut retry with space for eight cuts. The
                    // simulated creation runs outside the pool lock.
                    let needs_page = *available.lock().unwrap() == 0;
                    if needs_page {
                        *made.lock().unwrap() += 1;
                        *available.lock().unwrap() = 8;
                    }
                    *available.lock().unwrap() -= 1;
                });
            }
        });
        assert_eq!(*made.lock().unwrap(), 1);
        assert_eq!(*available.lock().unwrap(), 0);
    }

    #[test]
    fn drain_and_reentrant_calls_do_not_wait_or_release_the_owner() {
        let gate = Creation::new();
        let owner = gate.claim(true);
        assert!(!owner.bypass);
        assert!(gate.claim(true).bypass);
        thread::scope(|scope| {
            scope.spawn(|| {
                let drain = gate.claim(false);
                assert!(drain.bypass && !drain.joined && drain.bounded());
            });
        });
        assert!(gate.claim(false).bypass);
        drop(owner);
        assert!(!gate.claim(false).bypass);
    }

    #[test]
    fn expired_join_cannot_steal_the_creation_claim() {
        let gate = Creation::new();
        let owner = gate.claim(true);
        thread::scope(|scope| {
            scope.spawn(|| {
                let join = gate.claim_for(true, std::time::Duration::ZERO);
                assert!(join.joined && join.backup && !join.bypass && !join.rescue);
                assert!(gate.claim(true).bypass);
            });
        });
        assert!(gate.claim(false).bypass);
        drop(owner);
        assert!(!gate.claim(false).bypass);
    }

    #[test]
    fn nine_expired_joins_allow_only_one_more_shared_mapping() {
        let gate = Creation::new();
        let original = gate.claim(true);
        let together = Barrier::new(9);
        thread::scope(|scope| {
            let workers: Vec<_> = (0..9).map(|_| scope.spawn(|| {
                let c = gate.claim_for(true, std::time::Duration::ZERO);
                together.wait();
                assert!(c.joined && !c.bypass && c.backup != c.rescue);
                assert!(c.bounded());
                (c.backup, c.rescue)
            })).collect();
            let claims: Vec<_> = workers.into_iter().map(|t| t.join().unwrap()).collect();
            assert_eq!(claims.iter().filter(|c| c.0).count(), 1);
            assert_eq!(claims.iter().filter(|c| c.1).count(), 8);
        });
        assert!(gate.claim(false).bypass);
        drop(original);
        assert!(!gate.claim(false).bypass);
    }

    #[test]
    fn releasing_the_first_slot_preserves_a_live_backup() {
        let gate = Creation::new();
        let first = gate.claim(true);
        let barrier = Barrier::new(2);
        thread::scope(|scope| {
            scope.spawn(|| {
                let second = gate.claim_for(true, std::time::Duration::ZERO);
                barrier.wait();
                barrier.wait();
                assert!(second.backup && second.bounded() && gate.claim(true).bypass);
            });
            barrier.wait();
            drop(first);
            assert!(gate.claim(false).bypass);
            let next = gate.claim_for(true, std::time::Duration::ZERO);
            barrier.wait();
            assert!(next.backup && !next.rescue && !next.bounded());
            assert!(!next.joined, "a bounded backup cannot publish a shared page");
        });
        assert!(!gate.claim(false).bypass);
    }

    #[test]
    fn cancellation_and_unwind_release_the_creation_claim() {
        let gate = Creation::new();
        let cancelled = || {
            let _claim = gate.claim(true);
            None::<()>
        };
        assert!(cancelled().is_none());
        assert!(!gate.claim(false).bypass);
        let result = std::panic::catch_unwind(|| {
            let _claim = gate.claim(true);
            panic!("simulated arena creation failure");
        });
        assert!(result.is_err());
        assert!(!gate.claim(false).bypass);
    }
}
