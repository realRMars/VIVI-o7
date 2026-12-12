//! Keep at most one previous mapped upload buffer. Rewinding it needs three
//! separate facts: no worker is still filling a cut, no copy is waiting for
//! take(), and the last submission that took a copy has actually finished.
//! All transitions happen under the existing pieces lock. Discarding a slot
//! never recycles its bytes: each outstanding cut and copy owns its resource.

struct Slot<T> {
    value: T,
    used: u64,
    writers: usize,
    queued: bool,
    last_sent: u64,
}

impl<T> Slot<T> {
    fn idle(&self, finished: u64) -> bool {
        self.writers == 0 && !self.queued && finished != u64::MAX && self.last_sent <= finished
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Counts {
    pub(super) made: u64,
    pub(super) reused: u64,
    pub(super) raced: u64,
    pub(super) trimmed: u64,
}

pub(super) struct Pool<T> {
    current: Option<Slot<T>>,
    previous: Option<Slot<T>>,
    cold: bool,
    pub(super) counts: Counts,
}

impl<T> Default for Pool<T> {
    fn default() -> Self {
        Self { current: None, previous: None, cold: false, counts: Counts::default() }
    }
}

impl<T> Pool<T> {
    /// Return an unused allocation or a displaced resource to drop outside
    /// the lock. Only check the submission counter when the buffer fills.
    pub(super) fn cut(
        &mut self, bytes: u64, made: Option<T>, finished: impl FnOnce() -> u64,
    ) -> Option<(&T, u64, Option<T>)> {
        debug_assert!(bytes > 0 && bytes <= super::UPLOAD);
        let mut release = made;
        if self.current.as_ref().is_none_or(|s| s.used + bytes > super::UPLOAD) {
            let done = finished();
            if self.current.as_ref().is_some_and(|s| s.idle(done)) {
                self.current.as_mut()?.used = 0;
                self.counts.reused += 1;
            } else if self.previous.as_ref().is_some_and(|s| s.idle(done)) {
                std::mem::swap(&mut self.previous, &mut self.current);
                self.current.as_mut()?.used = 0;
                self.cold = false;
                self.counts.reused += 1;
            } else {
                let value = release.take()?;
                let slot = Slot { value, used: 0, writers: 0, queued: false, last_sent: 0 };
                release = std::mem::replace(&mut self.previous, self.current.replace(slot)).map(|s| s.value);
                self.cold = false;
                self.counts.made += 1;
                return self.claim(bytes, release);
            }
        }
        // A different worker made room while our driver call was running.
        self.counts.raced += u64::from(release.is_some());
        self.claim(bytes, release)
    }

    fn claim(&mut self, bytes: u64, release: Option<T>) -> Option<(&T, u64, Option<T>)> {
        let slot = self.current.as_mut()?;
        let at = slot.used;
        slot.used += bytes;
        slot.writers += 1;
        Some((&slot.value, at, release))
    }

    /// A CPU writer can outlive several rollovers. Its resource may already
    /// have left both slots, in which case it can never be rewound by us.
    pub(super) fn written(&mut self, matches: impl Fn(&T) -> bool, queued: bool) {
        for slot in [&mut self.current, &mut self.previous].into_iter().flatten() {
            if matches(&slot.value) {
                slot.writers -= 1;
                slot.queued |= queued;
                break;
            }
        }
    }

    /// Called under the same lock that drains the entire pending vector.
    pub(super) fn sent(&mut self, number: u64) {
        for slot in [&mut self.current, &mut self.previous].into_iter().flatten() {
            if slot.queued {
                slot.last_sent = if number == 0 { u64::MAX } else { slot.last_sent.max(number) };
                slot.queued = false;
            }
        }
    }

    /// One full sweep interval without a rotation is enough to drop the spare.
    pub(super) fn trim(&mut self, finished: u64) -> Option<T> {
        if std::mem::replace(&mut self.cold, true) && self.previous.as_ref()?.idle(finished) {
            self.counts.trimmed += 1;
            return self.previous.take().map(|s| s.value);
        }
        None
    }

    pub(super) fn retained(&self) -> u64 {
        u64::from(self.current.is_some()) + u64::from(self.previous.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::{Pool, super::UPLOAD};

    #[test]
    fn worker_then_queue_then_completion_each_prevent_reuse() {
        let mut p = Pool::default();
        let half = UPLOAD / 2;
        assert_eq!(p.cut(half, Some(1), || 0), Some((&1, 0, None)));
        assert_eq!(p.cut(half, None, || 0), Some((&1, half, None)));
        p.written(|&id| id == 1, true);
        p.sent(5);
        assert!(p.cut(16, None, || 5).is_none()); // second writer still active
        p.written(|&id| id == 1, true);
        assert!(p.cut(16, None, || 6).is_none()); // not yet submitted
        p.sent(7);
        p.sent(8); // no copies from 8, so 7 alone will suffice
        assert!(p.cut(16, None, || 6).is_none());
        assert!(p.cut(16, None, || u64::MAX).is_none());
        assert_eq!(p.cut(16, None, || 7), Some((&1, 0, None)));
    }

    #[test]
    fn stale_and_evicted_writers_cannot_release_another_buffer() {
        let mut p = Pool::default();
        for id in 1..=3 {
            assert_eq!(p.cut(UPLOAD, Some(id), || 0), Some((&id, 0, (id == 3).then_some(1))));
        }
        p.written(|&id| id == 1, false);
        assert!(p.cut(16, None, || 10).is_none());
        p.written(|&id| id == 2, false);
        assert_eq!(p.cut(16, Some(4), || 10), Some((&2, 0, Some(4))));
        assert_eq!((p.counts.made, p.counts.reused, p.counts.raced), (3, 1, 1));
        assert_eq!(p.retained(), 2);
        assert_eq!(p.trim(10), None);
        assert_eq!(p.trim(10), None);
        p.written(|&id| id == 3, true);
        p.sent(11);
        assert_eq!(p.trim(10), None);
        assert_eq!(p.trim(11), Some(3));
        assert_eq!(p.retained(), 1);
    }

    #[test]
    fn mixed_cancellation_cannot_erase_a_pending_copy() {
        let mut p = Pool::default();
        p.cut(16, Some(1), || 0).unwrap();
        p.cut(UPLOAD - 16, None, || panic!("room left")).unwrap();
        p.written(|_| true, true);
        p.written(|_| true, false);
        assert!(p.cut(16, None, || 9).is_none());
        p.sent(0);
        assert!(p.cut(16, None, || 10).is_none());
    }
}
