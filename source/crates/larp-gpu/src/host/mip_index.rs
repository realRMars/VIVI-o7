//! A drain must copy and transition textures in encounter order. Keep that
//! order in the caller's vector, and for larger drains index it by the same
//! identity as Arc::ptr_eq. Entries retain their Arc until the end of the
//! drain, so an address cannot be recycled while the index is in use.

use super::FastMap;

const LINEAR: usize = 32;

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
            if let Some(i) = seen.iter().position(|s| identity(s) == key) {
                return Some(i);
            }
            let item = make()?;
            let i = seen.len();
            seen.push(item);
            if i == LINEAR {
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
