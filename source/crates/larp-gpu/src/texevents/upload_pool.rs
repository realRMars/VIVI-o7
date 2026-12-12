//! Texture staging has one active mapping and at most one previous mapping.
//! Every writer, pending upload, unsent CPU image and retirement batch owns
//! the same Arc for a mapping. Only exclusive ownership allows a rewind.
//! The queue serialises cuts, never the work that fills or consumes one.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::ThreadId;

use super::ARENA;

/// Serialise speculative arena creation after a miss. Neither this mutex
/// nor QUEUE is held in the driver. The drain and callers it can join
/// keep the original allocation path when someone else owns the claim.
pub(super) struct Creation {
    owner: Mutex<Option<ThreadId>>,
    ready: Condvar,
}

pub(super) struct Claim<'a> {
    gate: &'a Creation,
    pub joined: bool,
    pub bypass: bool,
}

impl Creation {
    pub const fn new() -> Self {
        Self { owner: Mutex::new(None), ready: Condvar::new() }
    }

    /// Call outside QUEUE. Always retry the cut after claiming, even if
    /// nobody was waiting when we got here. A creator may have finished
    /// since the original miss. Never wait on our own driver callback.
    pub fn claim(&self, can_wait: bool) -> Claim<'_> {
        // Bound speculative waiting to the existing slow-stage threshold.
        // A delayed driver call must not hold back every texture producer.
        self.claim_for(can_wait, std::time::Duration::from_millis(4))
    }

    fn claim_for(&self, can_wait: bool, limit: std::time::Duration) -> Claim<'_> {
        let id = std::thread::current().id();
        let mut owner = self.owner.lock().unwrap_or_else(|e| e.into_inner());
        let busy = owner.is_some();
        if busy && (!can_wait || *owner == Some(id)) {
            return Claim { gate: self, joined: false, bypass: true };
        }
        if busy {
            let (next, _) = self.ready.wait_timeout_while(owner, limit, |v| v.is_some())
                .unwrap_or_else(|e| e.into_inner());
            owner = next;
            if owner.is_some() {
                return Claim { gate: self, joined: true, bypass: true };
            }
        }
        *owner = Some(id);
        Claim { gate: self, joined: busy, bypass: false }
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if !self.bypass {
            *self.gate.owner.lock().unwrap_or_else(|e| e.into_inner()) = None;
            self.gate.ready.notify_one();
        }
    }
}

pub(super) struct Arena<T> {
    pub buffer: Arc<T>,
    pub data: *mut u8,
    pub used: u64,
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
}

pub(super) struct Pool<T> {
    current: Option<Arena<T>>,
    previous: Option<Arena<T>>,
    cold: bool,
    pub counts: Counts,
}

impl<T> Default for Pool<T> {
    fn default() -> Self {
        Self { current: None, previous: None, cold: false, counts: Counts::default() }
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

    /// The cold spare leaves the pool after a full sweep interval without
    /// rotation. Outstanding slices still own it and it cannot be reused.
    pub fn trim(&mut self) -> Option<Arena<T>> {
        if self.cold && self.previous.is_some() {
            self.counts.trimmed += 1;
            return self.previous.take();
        }
        self.cold = true;
        None
    }

    pub fn retained(&self) -> u64 {
        u64::from(self.current.is_some()) + u64::from(self.previous.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arena(id: usize) -> Arena<usize> {
        Arena { buffer: Arc::new(id), data: std::ptr::null_mut(), used: 0 }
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
                assert!(drain.bypass && !drain.joined);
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
                assert!(join.joined && join.bypass);
            });
        });
        assert!(gate.claim(false).bypass);
        drop(owner);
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
