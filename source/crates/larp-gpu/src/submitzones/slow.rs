//! Identify long submission stalls without streaming an event trace.
//! Each thread times disjoint stretches of the existing submission zones.
//! A nested zone suspends its parent. Only stretches of at least 4 ms touch
//! shared stage counters. A separate clock measures the gap with no title
//! ExecuteCommandLists call open, across all threads. It can include useful
//! title work, blocking and idle time. It is not a GPU idle counter.
//!
//! The frame report drains peaks. A long stretch belongs to the interval
//! in which it ended. Maxima in one report need not be from the same frame.

use super::Place;
use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

const MIN_US: u64 = 4_000;
const STAGES: [Place; Place::FrameWait as usize + 1] = [
    Place::Lock, Place::Plan, Place::Blocked, Place::Sweep, Place::Begin,
    Place::AskOnce, Place::Steps, Place::Preludes, Place::Flush, Place::Snapshots,
    Place::PiecesSend, Place::TextureSend, Place::SmallSend, Place::CardBefore,
    Place::Execute, Place::After, Place::Sync, Place::Queue, Place::Join,
    Place::Most, Place::Land, Place::Release, Place::Present, Place::Signal,
    Place::Wait, Place::FrameWait,
];

static PEAK: [AtomicU64; STAGES.len()] = [const { AtomicU64::new(0) }; STAGES.len()];
static GAP: AtomicU64 = AtomicU64::new(0);
static CALLS: AtomicU64 = AtomicU64::new(0);

// Zero before the first call, then either the microsecond the last caller
// left, or BUSY plus the number of overlapping callers. A single atomic
// transition prevents a caller from reading a previous period's idle time.
const BUSY: u64 = 1 << 63;

fn begin(state: &AtomicU64, time: u64) -> u64 {
    let previous = state.fetch_update(Relaxed, Relaxed, |old| {
        Some(if old < BUSY { BUSY + 1 } else { old + 1 })
    }).unwrap_or(0);
    if previous == 0 || previous >= BUSY { 0 } else { time.saturating_sub(previous) }
}

fn end(state: &AtomicU64, time: u64) {
    let _ = state.fetch_update(Relaxed, Relaxed, |old| match old {
        n if n > BUSY + 1 => Some(n - 1),
        n if n == BUSY + 1 => Some(time.max(1)),
        _ => None,
    });
}

thread_local! {
    static CURRENT: Cell<Option<(Place, u64)>> = const { Cell::new(None) };
}

fn now() -> u64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_micros() as u64
}

fn change(next: Option<Place>, time: u64, record: impl FnOnce(Place, u64)) -> Option<Place> {
    let (prior, since) = CURRENT.replace(next.map(|p| (p, time)))?;
    let elapsed = time.saturating_sub(since);
    if elapsed >= MIN_US {
        record(prior, elapsed);
    }
    Some(prior)
}

fn record(place: Place, elapsed: u64) {
    PEAK[place as usize].fetch_max(elapsed, Relaxed);
}

pub(super) struct Scope {
    outer: Option<Place>,
    queue: bool,
    // Drop must resume the same thread's suspended stage.
    thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

pub(super) fn open(place: Place) -> Option<Scope> {
    if !crate::cardzones::times() {
        return None;
    }
    let time = now();
    let queue = matches!(place, Place::Queue);
    if queue {
        let gap = begin(&CALLS, time);
        if gap >= MIN_US {
            GAP.fetch_max(gap, Relaxed);
        }
    }
    Some(Scope { outer: change(Some(place), time, record), queue, thread: std::marker::PhantomData })
}

impl Drop for Scope {
    fn drop(&mut self) {
        let time = now();
        if self.queue {
            end(&CALLS, time);
        }
        let _ = change(self.outer, time, record);
    }
}

#[inline]
pub(super) fn stage(place: Place) {
    if crate::cardzones::times() {
        let _ = change(Some(place), now(), record);
    }
}

// TextureSend also spans the open buffer uploads. Keep its original peak
// for comparisons and split the work beneath it. These are independent
// maxima, not durations to be added to the outer peak or to one another.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Part {
    MipBudget, MipCopies, MipPublish, TextureEvents, OpenBuffers,
    MipLock, MipTrim, MipCard, MipHeap, MipTake,
    MipOpen, MipResolve, MipRecord, MipExecute,
    EventTake, EventReads, EventWait, EventSubmit, EventMirrors, EventFlips, EventLinger,
}

const PARTS: [Part; Part::EventLinger as usize + 1] = [
    Part::MipBudget, Part::MipCopies, Part::MipPublish, Part::TextureEvents, Part::OpenBuffers,
    Part::MipLock, Part::MipTrim, Part::MipCard, Part::MipHeap, Part::MipTake,
    Part::MipOpen, Part::MipResolve, Part::MipRecord, Part::MipExecute,
    Part::EventTake, Part::EventReads, Part::EventWait, Part::EventSubmit,
    Part::EventMirrors, Part::EventFlips, Part::EventLinger,
];
static PART_US: [AtomicU64; PARTS.len()] = [const { AtomicU64::new(0) }; PARTS.len()];
// Keep the slowest mirror loop and its own slot count together. A peak
// from a different batch cannot supply the count during a racing report.
static MIRRORS: AtomicU64 = AtomicU64::new(0);

fn mirror_peak(us: u64, count: usize) -> u64 {
    (us.min(u64::from(u32::MAX)) << 32) | (count as u64).min(u64::from(u32::MAX))
}

/// Submission clock. The default is off outside a submission.
#[derive(Default)]
pub(crate) struct TextureClock(Option<u64>);

impl TextureClock {
    pub(crate) fn start() -> Self {
        Self(crate::cardzones::times().then(now))
    }

    fn record(part: Part, elapsed: u64) {
        if elapsed >= MIN_US {
            PART_US[part as usize].fetch_max(elapsed, Relaxed);
        }
    }

    /// Time a nested step without advancing the outer interval. MipCard
    /// and MipHeap are inside MipTrim. MipLock and MipTrim are inside
    /// MipBudget. MipTake is part of MipCopies.
    /// EventWait measures one worker join within a batch of EventReads,
    /// inside EventTake. Event categories are nested in TextureEvents.
    pub(crate) fn measure<T>(&self, part: Part, work: impl FnOnce() -> T) -> T {
        if self.0.is_none() {
            return work();
        }
        let start = now();
        let result = work();
        Self::record(part, now().saturating_sub(start));
        result
    }

    pub(crate) fn mirror_batch(&self, count: usize) {
        if count != 0 && let Some(start) = self.0 {
            let us = now().saturating_sub(start);
            if us >= MIN_US {
                MIRRORS.fetch_max(mirror_peak(us, count), Relaxed);
            }
        }
    }

    pub(crate) fn finish(&mut self, part: Part) {
        if let Some(start) = &mut self.0 {
            let end = now();
            Self::record(part, end.saturating_sub(*start));
            *start = end;
        }
    }
}

pub(crate) fn report() {
    use std::fmt::Write;
    let gap = GAP.swap(0, Relaxed);
    let mut line = String::new();
    for place in STAGES {
        let us = PEAK[place as usize].swap(0, Relaxed);
        if us > 0 {
            let _ = write!(line, " {place:?}={us}");
        }
    }
    for part in PARTS {
        let us = PART_US[part as usize].swap(0, Relaxed);
        if us > 0 {
            let _ = write!(line, " {part:?}={us}");
        }
    }
    let paired = MIRRORS.swap(0, Relaxed);
    if paired != 0 {
        let _ = write!(line, " mirror_batch_us={} mirror_slots={}", paired >> 32, paired as u32);
    }
    tracing::info!(target: "larp_gpu::framewaits",
        "submission peaks us (>=4000, zero or absent below threshold): between_calls={gap}{line}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_execute_calls_do_not_create_phantom_gaps() {
        let state = AtomicU64::new(0);
        assert_eq!(begin(&state, 90_000), 0);
        assert_eq!(begin(&state, 95_000), 0);
        end(&state, 130_000);
        assert_eq!(begin(&state, 200_000), 0);
        end(&state, 201_000);
        end(&state, 202_000);
        assert_eq!(begin(&state, 703_174), 501_174);
        end(&state, 703_175);
        assert_eq!(begin(&state, 703_174), 0);
    }

    #[test]
    fn nested_wait_is_not_charged_to_the_parent_lock() {
        let saved = CURRENT.take();
        let mut spans = Vec::new();
        let mut store = |p: Place, us| spans.push((p as usize, us));
        let _ = change(Some(Place::Lock), 0, &mut store);
        let outer = change(Some(Place::Most), 3_999, &mut store);
        let _ = change(outer, 103_999, &mut store);
        let _ = change(Some(Place::Execute), 106_000, &mut store);
        let _ = change(None, 110_000, &mut store);
        assert_eq!(spans, [(Place::Most as usize, 100_000), (Place::Execute as usize, 4_000)]);
        assert!(CURRENT.get().is_none());
        CURRENT.set(saved);
    }

    #[test]
    fn nested_measurements_preserve_the_parent_and_return_the_work_once() {
        for start in [None, Some(17)] {
            let timer = TextureClock(start);
            let mut calls = 0;
            let value = timer.measure(Part::MipTrim, || timer.measure(Part::MipHeap, || {
                calls += 1;
                42
            }));
            assert_eq!((calls, value, timer.0), (1, 42, start));
        }
    }

    #[test]
    fn mirror_count_follows_the_slowest_batch() {
        let paired = mirror_peak(5000, 2000).max(mirror_peak(6000, 3));
        assert_eq!((paired >> 32, paired as u32), (6000, 3));
    }

    #[test]
    fn every_stage_has_one_peak_counter() {
        for (i, part) in PARTS.iter().enumerate() {
            assert_eq!(i, *part as usize);
        }
        for (i, stage) in STAGES.iter().enumerate() {
            assert_eq!(i, *stage as usize);
        }
    }
}
