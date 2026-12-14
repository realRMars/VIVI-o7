//! Stream a single run directly when the input already proves its order and disjointness.

/// Preserve relative order on both sides. An all-upload or all-readback
/// batch keeps its allocation and needs no second buffer. Mixed batches
/// compact one side in place, moving only the other side into a new Vec.
pub(super) fn separate<T>(mut items: Vec<T>, selected: impl Fn(&T) -> bool) -> (Vec<T>, Vec<T>) {
    let Some(first) = items.first().map(&selected) else {
        return (Vec::new(), items);
    };
    let other = items.extract_if(1.., |item| selected(item) != first).collect();
    if first { (items, other) } else { (other, items) }
}

/// Destination and source identity, byte offsets, length and accounting class.
pub(super) type Info = (usize, usize, u64, u64, u64, usize);

pub(super) enum Runs {
    Direct(std::ops::Range<usize>),
    Indexed { runs: Vec<Vec<usize>>, ordered: Option<usize>, sent: usize },
}

// If already in emission order and disjoint, the input itself is the sole run.
// The destination offset must still increase across source changes.
fn linear(n: usize, info: &impl Fn(usize) -> Info) -> bool {
    let mut prev = None;
    for i in 0..n {
        let (dst, src, at, _, len, _) = info(i);
        let Some(end) = at.checked_add(len) else {
            return false;
        };
        if len == 0 || prev.is_some_and(|(d, s, e)| dst < d || (dst == d && (src < s || at < e))) {
            return false;
        }
        prev = Some((dst, src, end));
    }
    n != 0
}

pub(super) fn prepare(
    n: usize,
    info: impl Fn(usize) -> Info,
    fallback: impl FnOnce() -> Vec<Vec<usize>>,
) -> Runs {
    if linear(n, &info) {
        Runs::Direct(0..n)
    } else {
        Runs::Indexed { runs: fallback(), ordered: None, sent: 0 }
    }
}

impl Runs {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Direct(_) => 1,
            Self::Indexed { runs, .. } => runs.len(),
        }
    }
    pub(super) fn emit(
        &mut self,
        k: usize,
        info: impl Fn(usize) -> Info,
        batch: bool,
        copy: impl FnMut(usize, u64),
    ) {
        match self {
            Self::Direct(range) => send(range.clone(), info, batch, copy),
            // heap_prefix already ordered this run, even when the cut
            // proved unsuitable or no second list could be reserved.
            Self::Indexed { runs, ordered: Some(r), sent } if k == *r => {
                send(runs[k][*sent..].iter().copied(), info, batch, copy)
            }
            Self::Indexed { runs, .. } => emit(&mut runs[k], info, batch, copy),
        }
    }

    // Run 550's worst batch took 113 ms to emit 13,735 copies across
    // six runs. A short initial run can precede the fragmented heap.
    // Probe only the first large run. Keep barriers on their original
    // sides and split *inside* that run, between whole folded commands.
    pub(super) fn heap_prefix(&mut self, info: impl Fn(usize) -> Info) -> Option<(usize, usize)> {
        match self {
            Self::Direct(range) => prefix(range.clone(), info).map(|cut| (0, cut)),
            Self::Indexed { runs, ordered, sent } => {
                let k = runs.iter().position(|run| run.len() >= MIN_INPUTS)?;
                let candidate = &mut runs[k][*sent..];
                if *ordered != Some(k) {
                    order(candidate, &info);
                    *ordered = Some(k);
                }
                prefix(candidate.iter().copied(), info).map(|cut| (k, cut))
            }
        }
    }

    /// Earlier runs have already been emitted, including the barrier
    /// before this run. A failed second lease never consumes an index.
    pub(super) fn emit_prefix(&mut self, (k, cut): (usize, usize), info: impl Fn(usize) -> Info, copy: impl FnMut(usize, u64)) {
        match self {
            Self::Direct(range) => {
                debug_assert_eq!(k, 0);
                let start = range.start;
                range.start += cut;
                send(start..range.start, info, true, copy);
            }
            Self::Indexed { runs, ordered, sent } => {
                debug_assert_eq!(*ordered, Some(k));
                let from = *sent;
                *sent += cut;
                send(runs[k][from..*sent].iter().copied(), info, true, copy);
            }
        }
    }
}

// On R the median peak batch in the dense view recorded 5,553
// commands, yet not one early send fired. Fragmented small writes
// consume recording time even when the payload is well below 4 MiB.
const MIN_INPUTS: usize = 3072;
const PREFIX_COMMANDS: usize = 1536;
const TAIL_COMMANDS: usize = 1024;
const SMALL_COMMANDS: usize = 1792;
const PREFIX_BYTES: u64 = 4 << 20;

fn prefix(indices: impl ExactSizeIterator<Item = usize>, info: impl Fn(usize) -> Info) -> Option<usize> {
    if indices.len() < MIN_INPUTS {
        return None;
    }
    let mut previous = None;
    let mut commands = 0usize;
    let mut bytes = 0u64;
    let mut cut = None;
    for (n, i) in indices.enumerate() {
        let (dst, src, at, offset, len, class) = info(i);
        if class == super::CopyClass::Heap as usize {
            if previous != Some((dst, src, at, offset)) {
                if cut.is_none() && commands >= PREFIX_COMMANDS && (bytes >= PREFIX_BYTES || commands >= SMALL_COMMANDS) {
                    cut = Some(n);
                    commands = 0;
                }
                commands += 1;
                if cut.is_some() && commands >= TAIL_COMMANDS {
                    return cut;
                }
            }
            bytes = bytes.saturating_add(len);
            previous = Some((dst, src, at.checked_add(len)?, offset.checked_add(len)?));
        } else {
            previous = None;
        }
    }
    None
}

// The overlap pass leaves a permutation of the input, sorted by destination
// and offset except inside clusters of more than two overlapping writes.
// Recycle its state bytes as one-based run numbers. Dropped and small-run
// indices have tag zero. Never move an index to a different barrier interval.
// If a cluster disturbed the order, order() still checks and sorts as needed.
pub(super) fn reuse_order(
    runs: &mut [Vec<usize>],
    items: &[(usize, u64, u64, u32)],
    tags: &mut [u8],
) {
    const LARGE: usize = 1024;
    if runs.len() > u8::MAX as usize || !runs.iter().any(|r| r.len() >= LARGE) {
        return;
    }
    tags.fill(0);
    for (k, run) in runs.iter_mut().enumerate() {
        if run.len() >= LARGE {
            for &i in &*run {
                tags[i] = (k + 1) as u8;
            }
            run.clear();
        }
    }
    for &(_, _, _, index) in items {
        let i = index as usize;
        let tag = tags[i];
        if tag != 0 {
            runs[usize::from(tag) - 1].push(i);
        }
    }
}

// A large disjoint batch normally arrives sorted by (destination, offset)
// from the overlap check. Thousands of heap writes usually draw from just
// two or three staging arenas. Within each destination a stable sort on
// source alone preserves offset order and avoids comparing all three keys
// through two levels of indirection. Verify the order before moving anything:
// ordered_copies, split runs and callers with batching off need no such promise.
fn order(run: &mut [usize], info: &impl Fn(usize) -> Info) {
    let key = |&i: &usize| {
        let c = info(i);
        (c.0, c.1, c.2)
    };
    if run.len() >= 1024 {
        let mut previous = None;
        let mut ordered = true;
        let by_offset = run.iter().all(|i| {
            let (dst, src, at) = key(i);
            if let Some((d, s, a)) = previous {
                if dst < d || (dst == d && at <= a) {
                    return false;
                }
                ordered &= dst != d || src >= s;
            }
            previous = Some((dst, src, at));
            true
        });
        if by_offset {
            if !ordered {
                for group in run.chunk_by_mut(|&a, &b| info(a).0 == info(b).0) {
                    group.sort_by_key(|&i| info(i).1);
                }
            }
            return;
        }
    }
    run.sort_unstable_by_key(key);
}

fn emit(
    run: &mut [usize],
    info: impl Fn(usize) -> Info,
    batch: bool,
    copy: impl FnMut(usize, u64),
) {
    if batch && run.len() > 2 {
        order(run, &info);
    }
    send(run.iter().copied(), info, batch, copy);
}

// Fold adjacent source and destination spans only within the same barrier
// interval and accounting class. Never read the next descriptor twice.
fn send(
    indices: impl Iterator<Item = usize>,
    info: impl Fn(usize) -> Info,
    batch: bool,
    mut copy: impl FnMut(usize, u64),
) {
    if !batch {
        for i in indices {
            copy(i, info(i).4)
        }
        return;
    }
    let mut it = indices;
    let Some(mut first) = it.next() else { return };
    let mut current = info(first);
    for i in it {
        let next = info(i);
        let (dst, src, at, off, len, class) = current;
        if (dst, src, class) == (next.0, next.1, next.5)
            && at.checked_add(len) == Some(next.2)
            && off.checked_add(len) == Some(next.3)
            && let Some(total) = len.checked_add(next.4)
        {
            current.4 = total;
        } else {
            copy(first, len);
            first = i;
            current = next;
        }
    }
    copy(first, current.4);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn readbacks_and_uploads_keep_order_and_share_the_original_capacity() {
        for n in 0..=12 {
            for mask in 0..(1usize << n) {
                let items: Vec<usize> = (0..n).collect();
                let ptr = items.as_ptr();
                let yes = |&i: &usize| mask & (1 << i) != 0;
                let expected: (Vec<_>, Vec<_>) = (0..n).partition(yes);
                let calls = std::cell::Cell::new(0);
                let (read, up) = separate(items, |item| {
                    calls.set(calls.get() + 1);
                    yes(item)
                });
                assert_eq!(calls.get(), n);
                assert!(read.as_ptr() == ptr || up.as_ptr() == ptr);
                if read.is_empty() { assert_eq!(read.capacity(), 0); }
                if up.is_empty() { assert_eq!(up.capacity(), 0); }
                assert_eq!((read, up), expected);
            }
        }
    }

    fn sequence(v: &[Info], fast: bool, batch: bool) -> Vec<Vec<(usize, u64)>> {
        let fallback = || super::super::plan_copy_runs(v.len(), fast && batch, |i| (v[i].0, v[i].2, v[i].4));
        let mut p = if fast {
            prepare(v.len(), |i| v[i], fallback)
        } else {
            Runs::Indexed { runs: fallback(), ordered: None, sent: 0 }
        };
        (0..p.len())
            .map(|k| {
                let mut ops = vec![];
                p.emit(k, |i| v[i], batch, |i, n| ops.push((i, n)));
                ops
            })
            .collect()
    }

    #[test]
    fn probing_a_large_indexed_run_orders_it_only_once_even_without_a_split() {
        for fragmented in [false, true] {
            let input: Vec<Info> = (0..8192u64).rev().map(|i| {
                (1, 2 + (i % 3) as usize, i * 8192, i * 4096, 4096, if fragmented { 0 } else { 1 })
            }).collect();
            let info = |i: usize| input[i];
            let mut p = prepare(input.len(), info, || vec![(0..input.len()).collect()]);
            let cut = p.heap_prefix(info);
            assert_eq!(cut.is_some(), fragmented);
            let visits = std::cell::Cell::new(0);
            let read = |i| {
                visits.set(visits.get() + 1);
                info(i)
            };
            let mut copies = Vec::new();
            if let Some(n) = cut {
                p.emit_prefix(n, read, |i, bytes| copies.push((i, bytes)));
            }
            p.emit(0, read, true, |i, bytes| copies.push((i, bytes)));
            assert_eq!(visits.get(), input.len());
            assert_eq!(copies, sequence(&input, true, true)[0]);
        }
    }

    #[test]
    fn prefix_never_splits_a_fold_or_crosses_a_barrier() {
        for backwards in [false, true] {
            for overlap in [false, true] {
                // Every pair of 2 KiB cuts folds into one 4 KiB copy.
                let mut input: Vec<Info> = (0..8192u64).map(|i| {
                    (1, 2, i * 2048, i / 2 * 8192 + i % 2 * 2048, 2048, 0)
                }).collect();
                if backwards { input.reverse(); }
                if overlap { input.push((1, 2, 1024, 4096, 2048, 0)); }
                let info = |i: usize| input[i];
                let baseline = sequence(&input, true, true);
                for reserve in [false, true] {
                    let mut runs = prepare(input.len(), info, || {
                        super::super::plan_copy_runs(input.len(), true, |i| (input[i].0, input[i].2, input[i].4))
                    });
                    let cut = runs.heap_prefix(info).expect("large heap batch");
                    let mut emitted = vec![vec![]; runs.len()];
                    if reserve {
                        runs.emit_prefix(cut, info, |i, n| emitted[0].push((i, n)));
                        assert_eq!(emitted[0].len(), PREFIX_COMMANDS);
                    }
                    for (k, row) in emitted.iter_mut().enumerate() {
                        runs.emit(k, info, true, |i, n| row.push((i, n)));
                    }
                    assert_eq!(emitted, baseline);
                }
            }
        }
    }

    #[test]
    fn later_heap_prefix_preserves_prior_writes_tail_and_failed_lease() {
        let mut input = vec![(1, 7, 0, 0, 4096, 0), (1, 7, 2048, 8192, 2048, 0)];
        input.extend((1..=6400).rev().map(|i| (1, 7, i * 4096, i * 8192, 4096, 0)));
        input.push((1, 7, 6144, 1232, 2048, 0));
        let expected = sequence(&input, true, true);
        let info = |i: usize| input[i];
        for reserve in [false, true] {
            let mut runs = prepare(input.len(), info, || {
                super::super::plan_copy_runs(input.len(), true, |i| (input[i].0, input[i].2, input[i].4))
            });
            let cut = runs.heap_prefix(info).expect("large second run");
            assert_eq!(cut.0, 1);
            let mut got = vec![vec![]; runs.len()];
            for (k, run) in got.iter_mut().enumerate() {
                if reserve && k == cut.0 {
                    runs.emit_prefix(cut, info, |i, n| run.push((i, n)));
                    assert_eq!(run.len(), PREFIX_COMMANDS);
                }
                runs.emit(k, info, true, |i, n| run.push((i, n)));
            }
            assert_eq!(got, expected);
        }
    }

    #[test]
    fn prefix_requires_fragmentation_and_a_substantial_tail() {
        let candidate = |n, size, stride, class| prefix(0..n, |i| {
            (1, 2, i as u64 * size, i as u64 * stride, size, class)
        });
        assert_eq!(candidate(4096, 4096, 8192, 0), Some(PREFIX_COMMANDS));
        assert_eq!(candidate(MIN_INPUTS-1, 4096, 8192, 0), None);
        assert_eq!(candidate(4096, 4096, 4096, 0), None);
        assert_eq!(candidate(4096, 256, 4096, 0), Some(SMALL_COMMANDS));
        assert_eq!(candidate(4096, 4096, 8192, 1), None);
        assert_eq!(prefix(0..4096, |i| {
            let at = i as u64 * 4096;
            (1, 2, at, if i < 1600 { at * 2 } else { at }, 4096, 0)
        }), None);
    }

    #[test]
    fn scopes_never_cross_small_write_folds() {
        let v:Vec<Info>=(0..6144u64).map(|i|(1,2,i*16,i/2*128+i%2*16,16,0)).collect();
        let info=|i:usize|v[i];
        let mut plan=prepare(v.len(),info,||panic!());
        let cut=plan.heap_prefix(info).unwrap();
        assert_eq!(cut,(0,SMALL_COMMANDS*2));
        let mut result=Vec::new();
        plan.emit_prefix(cut,info,|i,n|result.push((i,n)));
        plan.emit(0,info,true,|i,n|result.push((i,n)));
        assert_eq!(result,(0..v.len()).step_by(2).map(|i|(i,32)).collect::<Vec<_>>());
    }

    #[test]
    #[ignore = "isolated native D3D12 copy queue"]
    fn early_heap_prefix_matches_unsplit_bytes_and_fence() {
        use super::super::{host, wait_test_support, CopyClass, CopyRef, Pool, COPY_COUNTS, COPY_LIST_COUNT};
        use std::sync::atomic::Ordering;
        use std::time::{Duration, Instant};
        let gpu = host().expect("native D3D12 host");
        eprintln!("Adapter {}", wait_test_support::adapter_name(gpu));
        assert!(crate::perf_flags::opt_copy_batch());
        let _guard = gpu.submitted.lock().unwrap_or_else(|e| e.into_inner());
        const N: usize = 4096;
        const BLOCK: usize = 4096;
        const SIZE: usize = N * BLOCK;
        let (upload, raw) = gpu.upload_buffer(Pool::Upload, SIZE as u64).expect("upload");
        let read = gpu.read_back_buffer(Pool::ReadBack, SIZE as u64).expect("readback");
        let mut bytes = vec![0u8; SIZE];
        let mut expected = vec![0u8; SIZE];
        for (turn, (split, overlap)) in [(false, false), (true, false), (true, true), (false, true), (true, false), (false, false)].into_iter().enumerate() {
            for (i, b) in bytes.iter_mut().enumerate() {
                *b = (i.wrapping_mul(53) ^ i >> 12 ^ i >> 17 ^ turn * 37) as u8;
            }
            // SAFETY: previous turn completed, and this private mapping is SIZE bytes.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), raw, SIZE) };
            let mut refs = Vec::new();
            // The last pair starts with one short run and a partial
            // overwrite. The 4096-command second run may be sent early.
            if turn >= 4 {
                refs.push(CopyRef {
                    class: CopyClass::Heap, to: &read, from: &upload, at: 0,
                    offset: 0, len: BLOCK as u64,
                });
                expected[..BLOCK].copy_from_slice(&bytes[..BLOCK]);
            }
            for i in 0..N + usize::from(overlap) {
                let at = if i == N || (i == 0 && turn >= 4) { BLOCK / 2 } else { i * BLOCK };
                let len = if i == 0 && turn >= 4 { BLOCK / 2 } else { BLOCK };
                let offset = ((i * 47 + 3) % N) * BLOCK;
                expected[at..at + len].copy_from_slice(&bytes[offset..offset + len]);
                refs.push(CopyRef {
                    class: if split { CopyClass::Heap } else { CopyClass::Pieces },
                    to: &read, from: &upload, at: at as u64, offset: offset as u64, len: len as u64,
                });
            }
            let before = COPY_COUNTS[COPY_LIST_COUNT].load(Ordering::Relaxed);
            let target = gpu.copy_sent.load(Ordering::Acquire) + 1;
            let start = Instant::now();
            gpu.send_upload_batch(turn as u64 + 1, &refs);
            let submit = start.elapsed();
            assert_eq!(gpu.copy_sent.load(Ordering::Acquire), target);
            assert_eq!(COPY_COUNTS[COPY_LIST_COUNT].load(Ordering::Relaxed) - before, if split { 2 } else { 1 });
            // SAFETY: all resources retained until the submission's only copy fence lands.
            while unsafe { gpu.copy_fence.GetCompletedValue() } != target {
                assert!(start.elapsed() < Duration::from_secs(10), "upload did not land");
                std::thread::yield_now();
            }
            eprintln!("split={split}, overlap={overlap}, later={}, submit={submit:?}, landed={:?}", turn >= 4, start.elapsed());
            // SAFETY: readback is private and the entire destination has landed.
            unsafe {
                let mut data = std::ptr::null_mut();
                read.Map(0, None, Some(&mut data)).unwrap();
                let actual = std::slice::from_raw_parts(data.cast::<u8>(), SIZE);
                let mismatch = actual.iter().zip(&expected).position(|(a, b)| a != b);
                read.Unmap(0, Some(&windows::Win32::Graphics::Direct3D12::D3D12_RANGE { Begin: 0, End: 0 }));
                assert_eq!(mismatch, None, "turn {turn}");
            }
        }
        // SAFETY: the last turn completed before the mapping is retired.
        unsafe { upload.Unmap(0, None) };
    }

    #[test]
    fn reusing_disjoint_order_preserves_every_copy_and_barrier() {
        for n in [2, 3, 31, 32, 33, 375, 1024, 9294] {
            for sources in [1, 8] {
                let mut v: Vec<Info> = (0..n).rev().map(|i| {
                    let at = (i / 5) as u64 * 16;
                    (i % 5, i % sources, at, at + 256, 16, i % 2)
                }).collect();
                for batch in [false, true] {
                    assert_eq!(sequence(&v, true, batch), sequence(&v, false, batch));
                }
                let same = v[n / 2];
                v.push(same);
                v.push((same.0, 1, same.2 + 8, 0, 16, 1));
                v.push((1, 2, 0, 0, 0, 1));
                for batch in [false, true] {
                    assert_eq!(sequence(&v, true, batch), sequence(&v, false, batch));
                }
            }
        }
    }

    #[test]
    fn split_heap_batches_preserve_writers_commands_and_barrier_positions() {
        for n in [1023usize, 1024, 1025, 1811] {
            for arenas in [1, 3, 17] {
                let mut data = Vec::new();
                for run in 0..4 {
                    // Partial overlap forces a new run. Duplicate writes
                    // and changing arenas exercise survivor filtering.
                    data.push((99, 3, (run * 8) as u64, 0, 16, 0));
                    for i in 0..n {
                        let slot = (i * 313) % n;
                        let at = (run * n + slot) as u64 * 32;
                        let item = (slot % 3, slot % arenas, at, at + 16, 32, i % 2);
                        data.push(item);
                        if i % 97 == 0 {
                            data.push(item);
                        }
                    }
                }
                let expected = sequence(&data, false, true);
                assert_eq!(expected.len(), 4);
                assert_eq!(sequence(&data, true, true), expected);
                assert_eq!(sequence(&data, true, false), sequence(&data, false, false));
                data.retain(|item| item.0 != 99);
                assert_eq!(sequence(&data, true, true), sequence(&data, false, true));
            }
        }
    }

    #[test]
    fn excessive_run_counts_keep_original_indices() {
        let mut runs = vec![vec![0]; 256];
        runs[0] = (0..1024).rev().collect();
        let expected = runs.clone();
        reuse_order(&mut runs, &[], &mut []);
        assert_eq!(runs, expected);
    }

    #[test]
    fn direct_only_for_disjoint_writes_in_emission_order() {
        let mut v = vec![
            (1, 1, 0, 0, 4, 0),
            (1, 1, 4, 4, 4, 0),
            (1, 1, 8, 8, 4, 1),
            (2, 1, 0, 0, 4, 0),
        ];
        assert!(linear(v.len(), &|i| v[i]));
        assert_eq!(sequence(&v, true, true), [vec![(0, 8), (2, 4), (3, 4)]]);
        assert_eq!(sequence(&v, true, false), sequence(&v, false, false));
        for bad in [
            (1, 1, 3, 4, 4, 0),
            (1, 0, 4, 4, 4, 0),
            (0, 1, 4, 4, 4, 0),
            (1, 1, 4, 4, 0, 0),
            (1, 1, u64::MAX, 4, 4, 0),
        ] {
            v[1] = bad;
            assert!(!linear(v.len(), &|i| v[i]));
        }
        assert_eq!(prepare(0, |_| unreachable!(), Vec::new).len(), 0);
    }

    #[test]
    fn multiple_upload_arenas_keep_the_exact_command_order() {
        for n in [1023, 1024, 6509, 6922, 11584] {
            for sources in [1, 2, 3, 17] {
                let v: Vec<Info> = (0..n).map(|i| {
                    let at = (i * 16) as u64;
                    (i / 4096, (i * 37) % sources, at, at + 32, 16, i % 2)
                }).collect();
                let mut expected: Vec<usize> = (0..n).collect();
                let mut actual = expected.clone();
                expected.sort_unstable_by_key(|&i| (v[i].0, v[i].1, v[i].2));
                order(&mut actual, &|i| v[i]);
                assert_eq!(actual, expected);
                // A single late inversion invalidates the offset proof.
                actual = (0..n).collect();
                actual.swap(n - 1, n - 2);
                order(&mut actual, &|i| v[i]);
                assert_eq!(actual, expected);
                actual.reverse();
                order(&mut actual, &|i| v[i]);
                assert_eq!(actual, expected);
            }
        }
    }

    #[test]
    fn direct_and_indexed_emission_agree() {
        let mut seed = 391u64;
        for trial in 0..1200 {
            let mut v = vec![];
            for i in 0..trial % 97 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let d = (seed >> 60) as usize % 3;
                let pos = match trial % 4 {
                    0 => i * 8,
                    1 => ((seed >> 30) % 4) * 7,
                    2 => 0,
                    _ => (seed >> 31) % 48,
                };
                let len = if trial % 4 == 3 { 1 + seed % 20 } else { 7 };
                v.push((d, 2, pos, i * 32, len, i as usize % 2));
            }
            for batch in [false, true] {
                assert_eq!(sequence(&v, true, batch), sequence(&v, false, batch));
            }
        }
    }

    #[test]
    fn direct_emission_preserves_order_and_source_gaps() {
        let mut v = Vec::new();
        for i in 0..512u64 {
            v.push((
                (i / 128) as usize,
                (i / 32) as usize,
                i * 4,
                i * 4 + i / 7,
                4,
                (i / 9) as usize % 2,
            ));
        }
        assert!(linear(v.len(), &|i| v[i]));
        for batch in [false, true] {
            assert_eq!(sequence(&v, true, batch), sequence(&v, false, batch));
        }
        // A source change does not allow overlap in the same destination.
        v[32].2 = v[31].2;
        assert!(!linear(v.len(), &|i| v[i]));
    }
}
