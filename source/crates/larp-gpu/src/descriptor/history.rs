//! Heap passes request a consecutive interval of descriptor changes.
//! LarpCity #4910 and VODKA 0.6.2 retain a longer history to avoid a full
//! slot walk in a streaming burst. Here 64K entries per log bound tuple
//! storage to 2.5 MiB. A one-view lookup still checks at most 4096.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub(super) const KEEP: usize = 1 << 16;
static LONG: AtomicU64 = AtomicU64::new(0);
static GAPS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn report() -> (u64, u64) {
    (LONG.swap(0, Relaxed), GAPS.swap(0, Relaxed))
}

/// Producers assign one consecutive number per push under the same
/// lock. Both endpoints must still be covered; otherwise rescan.
pub(super) fn indices(
    first: u64, last: u64, len: usize, after: u64, upto: u64, previous: u64,
) -> Option<std::ops::Range<usize>> {
    if after >= upto {
        return Some(0..0);
    }
    let base = first.checked_sub(1)?;
    if after < base || upto > last || last.checked_sub(base) != Some(len as u64) {
        GAPS.fetch_add(1, Relaxed);
        return None;
    }
    if last - after > previous {
        LONG.fetch_add(1, Relaxed);
    }
    Some((after - base) as usize..(upto - base) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapped_log_ranges_match_the_reverse_walk_and_detect_lost_entries() {
        let mut log = std::collections::VecDeque::with_capacity(KEEP);
        for seq in 1..=KEEP as u64 + 7193 {
            if log.len() == KEEP { log.pop_front(); }
            log.push_back(seq);
        }
        let first = log[0];
        let last = log[KEEP - 1];
        for (after, upto) in [(first - 1, last), (last - 42_000, last), (last - 28_000, last - 5_000), (last - 1, last), (last, last)] {
            let r = indices(first, last, log.len(), after, upto, 4096).unwrap();
            let old: Vec<_> = log.iter().rev().filter(|&&x| x > after && x <= upto).copied().collect();
            assert_eq!(log.range(r).rev().copied().collect::<Vec<_>>(), old);
        }
        assert!(indices(first, last, KEEP, first - 2, last, 4096).is_none());
        assert!(indices(first, last, KEEP, first, last + 1, 4096).is_none());
        assert!(indices(first, last, KEEP - 1, first, last, 4096).is_none());
        assert_eq!(indices(1, 1, 1, u64::MAX, 0, 4096), Some(0..0));
    }
}
