//! A drain must copy and transition textures in encounter order. Keep that
//! order in the caller's vector, and for larger drains index it by the same
//! identity as Arc::ptr_eq. Entries retain their Arc until the end of the
//! drain, so an address cannot be recycled while the index is in use.

use super::{FastMap, Reuse};

const LINEAR: usize = 32;

// Match mip_wave's per-thread scratch ownership. Only a promoted drain
// takes the table, and a nested drain can never see the outer one's keys.
thread_local! {
    static SPARE: std::cell::Cell<FastMap<usize, usize>> = std::cell::Cell::default();
}

#[derive(Default)]
pub(super) struct Index(FastMap<usize, usize>);

impl Index {
    pub(super) fn find<T>(
        &mut self,
        seen: &mut Vec<T>,
        key: usize,
        identity: impl Fn(&T) -> usize,
        make: impl FnOnce() -> Option<T>,
    ) -> Option<usize> {
        if self.0.is_empty() {
            // exchange appends Shows after its upload or copy. Check
            // that freshly inserted destination first. Only successful
            // resolutions enter seen, once per identity, in encounter order.
            if let Some(i) = seen.iter().rposition(|s| identity(s) == key) {
                return Some(i);
            }
            let item = make()?;
            let i = seen.len();
            seen.push(item);
            if i == LINEAR {
                self.0 = SPARE.take();
                self.0.reserve(2 * LINEAR);
                self.0.extend(seen.iter().enumerate().map(|(j, s)| (identity(s), j)));
            }
            return Some(i);
        }
        match self.0.entry(key) {
            std::collections::hash_map::Entry::Occupied(slot) => Some(*slot.get()),
            std::collections::hash_map::Entry::Vacant(slot) => {
                let item = make()?;
                let i = seen.len();
                seen.push(item);
                slot.insert(i);
                Some(i)
            }
        }
    }

    pub(super) fn recycle(mut self) {
        if !self.0.is_empty() {
            // Drop oversized allocations under the host's usual byte cap.
            self.0.reuse();
            SPARE.set(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_and_small_drains_preserve_first_use_order_and_all_state_updates() {
        let mut index = Index::default();
        let mut actual = Vec::new();
        let mut expected: Vec<(usize, usize)> = Vec::new();
        for i in 0..8192 {
            let key = ((i * 317) % 521) << 8;
            let old = expected.iter().position(|s| s.0 == key).unwrap_or_else(|| {
                expected.push((key, 0));
                expected.len() - 1
            });
            let new = index.find(&mut actual, key, |s: &(usize, usize)| s.0, || Some((key, 0))).unwrap();
            assert_eq!(old, new);
            actual[new].1 += 1;
            expected[old].1 += 1;
        }
        assert_eq!(actual, expected);
    }

    #[test]
    fn showing_the_upload_destination_takes_one_linear_probe() {
        let mut index = Index::default();
        let mut seen = Vec::new();
        for key in 0..LINEAR {
            assert_eq!(index.find(&mut seen, key, |x| *x, || Some(key)), Some(key));
        }
        let probes = std::cell::Cell::new(0);
        let last = index.find(&mut seen, LINEAR - 1, |x| {
            probes.set(probes.get() + 1);
            *x
        }, || panic!("already resolved"));
        assert_eq!(last, Some(LINEAR - 1));
        assert_eq!(probes.get(), 1);
        assert_eq!(index.0.capacity(), 0);
    }

    #[test]
    fn promoted_tables_reuse_storage_without_sharing_or_retaining_keys() {
        fn fill(first: usize, count: usize) -> Index {
            let mut index = Index::default();
            let mut seen = Vec::new();
            for i in 0..count {
                let key = first + i;
                assert_eq!(index.find(&mut seen, key, |x| *x, || Some(key)), Some(i));
            }
            index
        }
        let outer = fill(0, LINEAR * 8);
        let capacity = outer.0.capacity();
        let inner = fill(10_000, LINEAR + 1);
        assert_eq!(outer.0.get(&0), Some(&0));
        assert!(!inner.0.contains_key(&0));
        inner.recycle();
        outer.recycle();
        fill(0, LINEAR).recycle();
        let next = fill(20_000, LINEAR + 1);
        assert_eq!(next.0.capacity(), capacity);
        assert_eq!(next.0.len(), LINEAR + 1);
        assert!(!next.0.contains_key(&0));
        next.recycle();
        let mut huge = fill(0, LINEAR + 1);
        huge.0.reserve(super::super::KEEP_BYTES / std::mem::size_of::<(usize, usize)>());
        huge.recycle();
        assert_eq!(SPARE.take().capacity(), 0);
    }

    #[test]
    fn failed_texture_creation_is_retryable_before_and_after_promotion() {
        let mut index = Index::default();
        let mut seen = Vec::new();
        for key in 0..LINEAR * 2 {
            assert_eq!(index.find(&mut seen, key, |x| *x, || None), None);
            assert_eq!(index.find(&mut seen, key, |x| *x, || Some(key)), Some(key));
            assert_eq!(index.find(&mut seen, key, |x| *x, || panic!("already live")), Some(key));
        }
        assert_eq!(seen.len(), LINEAR * 2);
    }
}
