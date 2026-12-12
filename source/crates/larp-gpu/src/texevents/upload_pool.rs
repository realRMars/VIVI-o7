//! Texture staging has one active mapping and at most one previous mapping.
//! Every writer, pending upload, unsent CPU image and retirement batch owns
//! the same Arc for a mapping. Only exclusive ownership allows a rewind.
//! The queue serialises cuts, never the work that fills or consumes one.

use std::sync::Arc;

use super::ARENA;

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
