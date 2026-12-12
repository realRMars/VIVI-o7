//! Streaming can touch many small buffers in the same 64 KiB. Keep the
//! immutable bounds beside the address so a query need not visit the live
//! piece tree for every neighbour while holding STATE.

const REACH: usize = 1 << 16;

struct Entry {
    address: u64,
    first: u16,
    last: u16,
    continued: bool,
}

#[derive(Default)]
pub(super) struct Index(crate::host::FastMap<usize, Vec<Entry>>);

impl Index {
    pub(super) fn insert(&mut self, address: u64, system: usize, len: usize) {
        let last = system + (len.max(1) - 1);
        for part in system / REACH..=last / REACH {
            let base = part * REACH;
            self.0.entry(part).or_default().push(Entry {
                address,
                first: system.saturating_sub(base) as u16,
                last: (last - base).min(REACH - 1) as u16,
                continued: base > system,
            });
        }
    }

    pub(super) fn remove(&mut self, address: u64, system: usize, len: usize) {
        let last = system + (len.max(1) - 1);
        for part in system / REACH..=last / REACH {
            if let Some(entries) = self.0.get_mut(&part) {
                entries.retain(|e| e.address != address);
                if entries.is_empty() {
                    self.0.remove(&part);
                }
            }
        }
    }

    pub(super) fn meeting(&self, a: usize, b: usize) -> Vec<u64> {
        let mut found = Vec::new();
        if b <= a {
            return found;
        }
        let start = a / REACH;
        for part in start..=(b - 1) / REACH {
            let Some(entries) = self.0.get(&part) else { continue };
            let base = part * REACH;
            let lo = a.saturating_sub(base) as u16;
            let hi = (b - 1 - base).min(REACH - 1) as u16;
            for e in entries {
                // A continuation after the query's first page was already
                // reported on an earlier page. A piece starting at byte zero
                // of this page is a distinct case.
                if (part == start || !e.continued) && e.first <= hi && lo <= e.last {
                    found.push(e.address);
                }
            }
        }
        found.sort_unstable();
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_page_edges_empty_buffers_and_reused_addresses() {
        let mut table = Index::default();
        table.insert(8, REACH - 1, 2 * REACH + 2);
        table.insert(3, REACH, 0);
        table.insert(2, REACH - 2, 2);
        assert_eq!(table.meeting(REACH - 2, REACH - 1), [2]);
        assert_eq!(table.meeting(REACH - 1, REACH), [2, 8]);
        assert_eq!(table.meeting(REACH, REACH + 1), [3, 8]);
        assert_eq!(table.meeting(REACH + 1, 3 * REACH + 2), [8]);
        assert_eq!(table.meeting(0, 4 * REACH), [2, 3, 8]);
        table.remove(8, REACH - 1, 2 * REACH + 2);
        table.insert(8, 5, 1);
        assert!(table.meeting(REACH + 1, 4 * REACH).is_empty());
        assert_eq!(table.meeting(5, 6), [8]);
        table.remove(2, REACH - 2, 2);
        table.remove(3, REACH, 0);
        table.remove(8, 5, 1);
        assert!(table.0.is_empty());
    }

    #[test]
    fn overlapping_stream_matches_live_ranges_after_each_change() {
        let mut live = std::collections::BTreeMap::new();
        let mut table = Index::default();
        let mut seed = 21u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 32) as usize
        };
        for k in 0..8000 {
            let address = (next() % 400) as u64;
            if let Some((at, len)) = live.remove(&address) {
                table.remove(address, at, len);
            }
            if k % 5 != 0 {
                let at = next() % (12 * REACH);
                let len = next() % if k % 7 == 0 { 4 * REACH } else { 1024 };
                table.insert(address, at, len);
                live.insert(address, (at, len));
            }
            let a = next() % (15 * REACH);
            let b = a + 1 + next() % (2 * REACH);
            let expected: Vec<_> = live.iter().filter_map(|(&addr, &(at, len))| {
                (at < b && a < at + len.max(1)).then_some(addr)
            }).collect();
            assert_eq!(table.meeting(a, b), expected);
        }
    }
}
