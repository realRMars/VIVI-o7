//! A streaming burst often repeats the same two roles for many copies.
//! Like VODKA's mip waves, group compatible transitions, never the actual
//! copy order. Resolve each endpoint once in the host. A role change
//! starts a new batch before the next copy can observe the previous one.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Task {
    pub op: usize,
    pub source: Option<usize>,
    pub dest: usize,
}

pub(super) const MAX: usize = 128;

// Reuse compact preparation storage across calls, like the renderer's
// persistent batch workspace in Infatoshi/cs2.c. Only indices survive.
// Take ownership across callbacks so re-entry gets an independent vector.
const RETAIN: usize = 4096;
thread_local! {
    static TASKS: std::cell::Cell<Vec<Task>> = const { std::cell::Cell::new(Vec::new()) };
    static ROLES: std::cell::Cell<Vec<usize>> = const { std::cell::Cell::new(Vec::new()) };
}

pub(super) fn take(len: usize) -> Vec<Task> {
    let mut tasks = TASKS.take();
    tasks.reserve(len);
    tasks
}

pub(super) fn recycle(mut tasks: Vec<Task>) {
    if tasks.capacity() <= RETAIN {
        tasks.clear();
        TASKS.set(tasks);
    }
}

/// Record a contiguous run. A bit per role tracked with the batch's
/// first position avoids clearing the resource table between batches.
pub(super) fn ordered(tasks: &[Task], resources: usize, mut record: impl FnMut(&[Task])) {
    if tasks.len() < 2 {
        if !tasks.is_empty() {
            record(tasks);
        }
        return;
    }
    let mut roles = ROLES.take();
    roles.clear();
    roles.resize(resources, 0usize);
    let mut start = 0;
    while start < tasks.len() {
        let read = 2 * start + 1;
        let write = read + 1;
        let mut end = start;
        for t in tasks.iter().skip(start).take(MAX) {
            if t.source == Some(t.dest) {
                // Preserve the old path for a self copy, in isolation.
                end += usize::from(end == start);
                break;
            }
            if roles[t.dest] == read || t.source.is_some_and(|s| roles[s] == write) {
                break;
            }
            roles[t.dest] = write;
            if let Some(s) = t.source {
                roles[s] = read;
            }
            end += 1;
        }
        record(&tasks[start..end]);
        start = end;
    }
    if roles.capacity() <= RETAIN {
        ROLES.set(roles);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_reuses_only_bounded_storage_and_nested_calls_are_independent() {
        let mut outer = take(32);
        let ptr = outer.as_ptr();
        outer.push(Task { op: 2, source: None, dest: 1 });
        let inner = take(32);
        assert_ne!(inner.as_ptr(), ptr);
        recycle(inner);
        recycle(outer);
        let next = take(4);
        assert_eq!(next.as_ptr(), ptr);
        assert!(next.is_empty());
        recycle(take(RETAIN + 1));
        assert_eq!(take(0).capacity(), 0);
    }

    #[test]
    fn reads_after_writes_and_writes_after_reads_start_a_new_batch() {
        let values = [(None, 1), (None, 2), (Some(1), 3), (Some(1), 2), (None, 1), (Some(2), 2), (None, 3)];
        let tasks: Vec<_> = values.into_iter().enumerate()
            .map(|(op, (source, dest))| Task { op, source, dest }).collect();
        let mut batches = vec![];
        ordered(&tasks, 4, |b| batches.push(b.iter().map(|x| x.op).collect::<Vec<_>>()));
        assert_eq!(batches, [vec![0, 1], vec![2, 3], vec![4], vec![5], vec![6]]);
    }

    #[test]
    fn independent_work_is_bounded_and_no_copy_is_lost_or_reordered() {
        let mut seed = 83u64;
        let mut tasks = Vec::new();
        for op in 0..100_000 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let source = (op > 4095 && op % 3 != 0).then_some((seed >> 39) as usize % 128);
            tasks.push(Task { op, source, dest: (seed >> 24) as usize % 128 });
        }
        let mut n = 0;
        let mut batches = 0;
        ordered(&tasks, 128, |batch| {
            batches += 1;
            assert!(!batch.is_empty() && batch.len() <= MAX);
            if n < 4096 {
                assert_eq!(batch.len(), MAX);
            }
            for t in batch {
                assert_eq!(tasks[n], *t);
                n += 1;
                if let Some(s) = t.source {
                    assert!(batch.len() == 1 || !batch.iter().any(|other| other.dest == s));
                }
            }
        });
        assert_eq!(n, tasks.len());
        assert!(batches < n / 4);
        ordered(&[], 0, |_| panic!("empty batch"));
    }
}
