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
use crate::framewaits::wake::Detail;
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
static GAP: std::sync::Mutex<Option<Gap>> = std::sync::Mutex::new(None);
static HEAP_SPLITS: AtomicU64 = AtomicU64::new(0);
static CALLS: AtomicU64 = AtomicU64::new(0);

// Zero before the first call. BUSY counts overlapping callers. At idle,
// store a local worker token and its exit time together. Only the final
// return can publish a boundary, so a racing entry cannot read a previous
// idle period. No OS thread IDs or handles are logged.
const BUSY: u64 = 1 << 63;
const TIME_BITS: u32 = 47;
const TIME_MASK: u64 = (1 << TIME_BITS) - 1;
static NEXT_WORKER: AtomicU64 = AtomicU64::new(1);

fn begin(state: &AtomicU64, time: u64) -> (u64, u16) {
    let previous = state.fetch_update(Relaxed, Relaxed, |old| {
        Some(if old < BUSY { BUSY + 1 } else { old + 1 })
    }).unwrap_or(0);
    if previous == 0 || previous >= BUSY {
        (0, 0)
    } else {
        (time.saturating_sub(previous & TIME_MASK), (previous >> TIME_BITS) as u16)
    }
}

fn end(state: &AtomicU64, time: u64, worker: u16) -> bool {
    // Beyond four years of uptime omit the sample instead of wrapping.
    let idle = if time > TIME_MASK { 0 } else { (u64::from(worker) << TIME_BITS) | time.max(1) };
    state.fetch_update(Relaxed, Relaxed, |old| match old {
        n if n > BUSY + 1 => Some(n - 1),
        n if n == BUSY + 1 => Some(idle),
        _ => None,
    }) == Ok(BUSY + 1)
}

#[derive(Clone, Copy, Default)]
struct Interval {
    owner: u16,
    frame: u64,
    cycles: Option<u64>,
    signal: u64,
    wait: u64,
    present: u64,
    event: u64,
    sleep: u64,
    single: u64,
    multi: u64,
    longest: u64,
    timeouts: u32,
    objects: u32,
    waits: u32,
    detail: Detail,
}

#[derive(Clone, Copy)]
struct Gap {
    us: u64,
    end: u64,
    frame: u64,
    from: u16,
    to: u16,
    same: Option<Interval>,
}

thread_local! {
    static CURRENT: Cell<Option<(Place, u64)>> = const { Cell::new(None) };
    // More than 65,535 distinct workers in one process disables same-thread
    // attribution for later workers. Token zero never identifies a worker.
    static WORKER: u16 = u16::try_from(NEXT_WORKER.fetch_add(1, Relaxed)).unwrap_or(0);
    static INTERVAL: Cell<Interval> = Cell::new(Interval::default());
}

// Reuse already-timed outer calls. This is a wall-time breakdown for the
// returning caller, not time charged to other producer or rendering threads.
pub(crate) fn timed_call(call: crate::framewaits::Call, us: u64) {
    use crate::framewaits::Call;
    if matches!(call, Call::Execute) { return; }
    let mut span = INTERVAL.get();
    let field = match call {
        Call::Signal => &mut span.signal,
        Call::Wait => &mut span.wait,
        Call::Present => &mut span.present,
        Call::EventPoll | Call::EventWait => &mut span.event,
        Call::Execute => return,
    };
    *field = field.saturating_add(us);
    INTERVAL.set(span);
}

// Only measure a wait by the worker that opened the idle interval. A
// submission by a peer invalidates that interval. No raw handles, pointers
// or OS thread IDs are logged. Never carry a wait across a new
// boundary (including a reentrant call on this thread).
fn idle_token(owner: u16, state: u64) -> Option<u64> {
    (owner != 0 && state < BUSY && state >> TIME_BITS == u64::from(owner)).then_some(state)
}

pub(crate) fn idle() -> Option<u64> {
    let owner = INTERVAL.get().owner;
    if owner == 0 { return None; }
    idle_token(owner, CALLS.load(Relaxed))
}

fn charge(span: &mut Interval, objects: u32, us: u64, timeout: bool) {
    let total = match objects {
        0 => &mut span.sleep,
        1 => &mut span.single,
        _ => &mut span.multi,
    };
    *total = total.saturating_add(us);
    span.waits = span.waits.saturating_add(1);
    span.timeouts = span.timeouts.saturating_add(u32::from(timeout));
    if us > span.longest {
        span.longest = us;
        span.objects = objects;
        span.detail = Detail::default();
    }
}

pub(crate) fn blocked(token: u64, objects: u32, us: u64, timeout: bool) {
    with_detail(token, objects, us, timeout, Detail::default());
}

pub(crate) fn with_detail(token: u64, objects: u32, us: u64, timeout: bool, detail: Detail) {
    if idle() != Some(token) { return; }
    let mut span = INTERVAL.get();
    let longest = us > span.longest;
    charge(&mut span, objects, us, timeout);
    if longest { span.detail = detail; }
    INTERVAL.set(span);
}

fn offer_gap(best: &mut Option<Gap>, gap: Gap) {
    if best.is_none_or(|prior| prior.us < gap.us) {
        *best = Some(gap);
    }
}

pub(crate) fn worker() -> u16 {
    WORKER.with(|&id| id)
}

fn same_worker(from: u16, to: u16, cycles: impl FnOnce() -> Option<u64>) -> Option<Interval> {
    if from == 0 || from != to { return None; }
    let mut span = INTERVAL.get();
    span.cycles = elapsed_cycles(span.cycles, cycles);
    Some(span)
}

pub(crate) fn heap_split() {
    if crate::cardzones::times() {
        HEAP_SPLITS.fetch_add(1, Relaxed);
    }
}

pub(crate) fn now() -> u64 {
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
        let (us, from) = begin(&CALLS, time);
        if us >= MIN_US {
            let to = worker();
            let gap = Gap { us, end: time, frame: crate::framewaits::present_sequence(),
                from, to, same: same_worker(from, to, thread_cycles) };
            // Keep this lock off the short path and away from OS queries,
            // tracing, and all actual command recording.
            offer_gap(&mut GAP.lock().unwrap_or_else(|e| e.into_inner()), gap);
        }
    }
    Some(Scope { outer: change(Some(place), time, record), queue, thread: std::marker::PhantomData })
}

impl Drop for Scope {
    fn drop(&mut self) {
        let time = now();
        if self.queue && end(&CALLS, time, worker()) {
            // One cycle sample per transition to idle. Only long gaps that
            // end on the same worker take a second sample.
            INTERVAL.set(Interval { owner: worker(), frame: crate::framewaits::present_sequence(),
                cycles: thread_cycles(), ..Interval::default() });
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
    FeedLock, FeedDrain, BufferPieces, BufferOwned, BufferSplit,
    BufferFeed, BufferTiles, BufferPack, BufferPlan, BufferList,
    BufferRecord, BufferExecute, BufferSignal, BufferRetire, BufferReadback,
    BufferSparse, BufferFallback,
    EventTake, EventReads, EventWait, EventSubmit, EventMirrors, EventFlips, EventLinger,
}

const PARTS: [Part; Part::EventLinger as usize + 1] = [
    Part::MipBudget, Part::MipCopies, Part::MipPublish, Part::TextureEvents, Part::OpenBuffers,
    Part::MipLock, Part::MipTrim, Part::MipCard, Part::MipHeap, Part::MipTake,
    Part::MipOpen, Part::MipResolve, Part::MipRecord, Part::MipExecute,
    Part::FeedLock, Part::FeedDrain, Part::BufferPieces, Part::BufferOwned, Part::BufferSplit,
    Part::BufferFeed, Part::BufferTiles, Part::BufferPack, Part::BufferPlan, Part::BufferList,
    Part::BufferRecord, Part::BufferExecute, Part::BufferSignal, Part::BufferRetire, Part::BufferReadback,
    Part::BufferSparse, Part::BufferFallback,
    Part::EventTake, Part::EventReads, Part::EventWait, Part::EventSubmit,
    Part::EventMirrors, Part::EventFlips, Part::EventLinger,
];
static PART_US: [AtomicU64; PARTS.len()] = [const { AtomicU64::new(0) }; PARTS.len()];
// Keep the size of a slow upload with its own wall time. This one
// atomic saturates at 16.78 s, 1,048,575 copies and just under 1 GiB.
// A tie in microseconds favours the larger copy count, then bytes.
// Only a slow batch publishes, and only the copy of the peak is locked.
// Never hold this guard across driver calls, byte summation or tracing.
static BUFFERS: std::sync::Mutex<BatchPeak> = std::sync::Mutex::new(BatchPeak::EMPTY);

#[derive(Clone, Copy, Default)]
struct BatchPeak {
    key: u64,
    detail: BatchDetail,
}

impl BatchPeak {
    const EMPTY: Self = Self { key: 0, detail: BatchDetail::EMPTY };

    fn offer(&mut self, key: u64, detail: BatchDetail) {
        if key > self.key {
            *self = Self { key, detail };
        }
    }
}

// Wall times include preemption. Compare against this thread's coarse CPU
// counter, which can advance in ticks larger than a short batch. Keep -1 for
// missing samples. Only time the large single-list path in detail.
#[derive(Clone, Copy, Default)]
pub(crate) struct BatchDetail {
    submission: u64,
    runs: usize,
    plan: u64,
    emit: u64,
    close: u64,
    commands: u64,
    heap: u64,
    cpu: Option<u64>,
    cycles: Option<u64>,
    emit_cycles: Option<u64>,
    end: u64,
    worker: u16,
    frame: u64,
}

// Raw scheduled-thread cycles, not elapsed time. The coarse CPU timer
// often reports 0 or 15,625 us for the same-size upload on this laptop.
// Sample the calling thread only. No per-copy query or background poll.
pub(crate) fn thread_cycles() -> Option<u64> {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Threading::GetCurrentThread;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryThreadCycleTime(thread: HANDLE, cycles: *mut u64) -> i32;
    }
    let mut cycles = 0;
    // SAFETY: pseudo-handle for the calling thread and one writable u64.
    let ok = unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) };
    (ok != 0).then_some(cycles)
}

fn elapsed_cycles(start: Option<u64>, end: impl FnOnce() -> Option<u64>) -> Option<u64> {
    let before = start?;
    end()?.checked_sub(before)
}

fn thread_us() -> Option<u64> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
    let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut end, mut kernel, mut user) = (z, z, z, z);
    // SAFETY: query only our own thread, writing to four distinct locals.
    if unsafe { GetThreadTimes(GetCurrentThread(), &mut created, &mut end, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let micros = |t: FILETIME| ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) / 10;
    Some(micros(kernel) + micros(user))
}

impl BatchDetail {
    const EMPTY: Self = Self { submission: 0, runs: 0, plan: 0, emit: 0, close: 0,
        commands: 0, heap: 0, cpu: None, cycles: None, emit_cycles: None, end: 0, worker: 0, frame: 0 };

    pub(crate) fn begin(timer: &TextureClock, submission: u64, copies: usize) -> Option<Self> {
        (timer.0.is_some() && copies >= 1024).then(|| Self {
            submission, cpu: thread_us(), cycles: thread_cycles(), ..Self::EMPTY
        })
    }

    pub(crate) fn planned(&mut self, runs: usize, timer: &TextureClock) {
        self.runs = runs;
        self.plan = timer.elapsed();
    }

    pub(crate) fn recording(&mut self) {
        self.emit_cycles = thread_cycles();
    }

    pub(crate) fn emitted(&mut self, timer: &TextureClock) {
        self.emit_cycles = elapsed_cycles(self.emit_cycles, thread_cycles);
        self.emit = timer.elapsed();
    }

    pub(crate) fn closed(&mut self, timer: &TextureClock, counters: &[u64]) {
        self.close = timer.elapsed().saturating_sub(self.emit);
        self.commands = counters.iter().step_by(2).sum();
        self.heap = counters[0];
    }
}
const FIELD: u64 = 0xF_FFFF;

fn upload_peak(us: u64, copies: usize, bytes: u64) -> u64 {
    (us.min(0xFF_FFFF) << 40) | ((copies as u64).min(FIELD) << 20) | bytes.div_ceil(1024).min(FIELD)
}

// Keep the slowest mirror loop and its own slot count together. A peak
// from a different batch cannot supply the count during a racing report.
type MirrorPeak = Option<(u64, crate::descriptor::MirrorStats)>;
static MIRRORS: std::sync::Mutex<MirrorPeak> = std::sync::Mutex::new(None);

fn offer_mirror(best: &mut MirrorPeak, key: u64, detail: crate::descriptor::MirrorStats) {
    if best.is_none_or(|(prior, _)| prior < key) {
        *best = Some((key, detail));
    }
}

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

    pub(crate) fn mirror_batch(&self, count: usize, stats: crate::descriptor::MirrorStats) {
        if count != 0 && let Some(start) = self.0 {
            let us = now().saturating_sub(start);
            if us >= MIN_US {
                let mut best = MIRRORS.lock().unwrap_or_else(|e| e.into_inner());
                offer_mirror(&mut best, mirror_peak(us, count), stats);
            }
        }
    }

    fn elapsed(&self) -> u64 {
        self.0.map_or(0, |start| now().saturating_sub(start))
    }

    // No extra walk to sum bytes on a normal submission.
    pub(crate) fn buffer_batch(&self, copies: usize, bytes: impl FnOnce() -> u64, sample: Option<BatchDetail>) {
        if copies == 0 { return; }
        let Some(start) = self.0 else { return };
        let end = now();
        let us = end.saturating_sub(start);
        if us >= MIN_US {
            let mut detail = sample.unwrap_or_default();
            // A batch peak and a gap peak may describe different frames. Bind
            // both to the same clock and local worker before drawing conclusions.
            detail.end = end;
            detail.worker = worker();
            detail.frame = crate::framewaits::present_sequence();
            detail.cycles = elapsed_cycles(detail.cycles, thread_cycles);
            detail.cpu = detail.cpu.and_then(|t| thread_us()?.checked_sub(t));
            let key = upload_peak(us, copies, bytes());
            BUFFERS.lock().unwrap_or_else(|e| e.into_inner()).offer(key, detail);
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
    let peak = GAP.lock().unwrap_or_else(|e| e.into_inner()).take();
    let gap = peak.map_or(0, |p| p.us);
    let mut line = format!(" heap_splits={}", HEAP_SPLITS.swap(0, Relaxed));
    if let Some(p) = peak {
        let _ = write!(line, " gap_age_us={}", now().saturating_sub(p.end));
        let _ = write!(line, " gap_end_us={} gap_to_frame={} gap_from_worker={} gap_to_worker={}",
            p.end, p.frame, p.from, p.to);
        if let Some(s) = p.same {
            let _ = write!(line, " gap_from_frame={} gap_cycles={} gap_signal_us={} gap_wait_us={} gap_present_us={} gap_event_us={}",
                s.frame, s.cycles.map_or(-1, |v| v as i64), s.signal, s.wait, s.present, s.event);
            let _ = write!(line, " gap_sleep_us={} gap_single_us={} gap_multi_us={} gap_longest_us={} gap_objects={} gap_wait_calls={} gap_timeouts={}",
                s.sleep, s.single, s.multi, s.longest, s.objects, s.waits, s.timeouts);
            s.detail.append(&mut line);
        }
    }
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
    let BatchPeak { key: batch, detail: b } = std::mem::take(
        &mut *BUFFERS.lock().unwrap_or_else(|e| e.into_inner())
    );
    if batch != 0 {
        let _ = write!(line, " buffer_batch_us={} buffer_copies={} buffer_kib={}",
            batch >> 40, (batch >> 20) & FIELD, batch & FIELD);
        let _ = write!(line, " batch_end_us={} batch_worker={} batch_frame={}", b.end, b.worker, b.frame);
        if b.commands > 0 {
            let _ = write!(line, " batch_submission={} batch_runs={} batch_plan_us={} batch_emit_us={} batch_close_us={} batch_cpu_us={} batch_commands={} batch_heap={}",
                b.submission, b.runs, b.plan, b.emit, b.close, b.cpu.map_or(-1, |t| t as i64), b.commands, b.heap);
            let _ = write!(line, " batch_cycles={} batch_emit_cycles={}",
                b.cycles.map_or(-1, |n| n as i64), b.emit_cycles.map_or(-1, |n| n as i64));
        }
    }
    let mirror = MIRRORS.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((paired, detail)) = mirror {
        let _ = write!(line, " mirror_batch_us={} mirror_slots={}", paired >> 32, paired as u32);
        let _ = write!(line, " mirror_contended={} mirror_stripe_us={} mirror_sleeps={} mirror_sleep_us={} mirror_samples={} mirror_read_us={} mirror_update_us={}",
            detail.contended, detail.stripe_us, detail.slept, detail.sleep_us,
            detail.samples, detail.read_us, detail.update_us);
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
        assert_eq!(begin(&state, 90_000), (0, 0));
        assert_eq!(begin(&state, 95_000), (0, 0));
        assert!(!end(&state, 130_000, 1));
        assert_eq!(begin(&state, 200_000), (0, 0));
        assert!(!end(&state, 201_000, 2));
        assert!(end(&state, 202_000, 3));
        assert_eq!(begin(&state, 703_174), (501_174, 3));
        assert!(end(&state, 703_175, u16::MAX));
        assert_eq!(begin(&state, 703_174), (0, u16::MAX));
        assert!(end(&state, TIME_MASK + 1, 5));
        assert_eq!(begin(&state, TIME_MASK + 2), (0, 0));
    }

    #[test]
    fn gap_detail_stays_with_the_returning_worker_and_the_winning_interval() {
        use crate::framewaits::Call;
        let saved = INTERVAL.replace(Interval { frame: 88, cycles: Some(400), ..Default::default() });
        for (kind, us) in [(Call::Execute, 99), (Call::Signal, 12), (Call::Wait, 15),
            (Call::Present, 200), (Call::EventPoll, 9), (Call::EventWait, 3)] {
            timed_call(kind, us);
        }
        assert!(same_worker(1, 2, || panic!("different workers")).is_none());
        assert!(same_worker(0, 0, || panic!("unknown worker")).is_none());
        let peak = Gap { us: 5100, end: 10000, frame: 89, from: 1, to: 1,
            same: same_worker(1, 1, || Some(580)) };
        let mut best = None;
        offer_gap(&mut best, peak);
        offer_gap(&mut best, Gap { us: 5099, frame: 100, same: None, ..peak });
        let got = best.unwrap();
        let s = got.same.unwrap();
        assert_eq!((got.frame, s.frame, s.cycles), (89, 88, Some(180)));
        assert_eq!((s.signal, s.wait, s.present, s.event), (12, 15, 200, 12));
        INTERVAL.set(saved);
    }

    #[test]
    #[ignore = "isolated process for the submission timeline with LARP_CARD_TIMES=1"]
    fn gap_probe_matches_waiting_worker_only() {
        use crate::framewaits::{object_wait, title_sleep};
        let scope = open(Place::Queue).expect("enable card timing");
        drop(scope);
        let token = idle().expect("owner");
        assert!(std::thread::spawn(|| idle().is_none()).join().unwrap());
        assert_eq!(object_wait(1, || {
            std::thread::sleep(std::time::Duration::from_millis(5));
            windows_sys::Win32::Foundation::WAIT_TIMEOUT
        }), windows_sys::Win32::Foundation::WAIT_TIMEOUT);
        title_sleep(7, 1, || std::thread::sleep(std::time::Duration::from_millis(1)));
        assert_eq!(object_wait(3, || 2), 2);
        let next = open(Place::Queue).unwrap();
        assert!(idle().is_none());
        let got = GAP.lock().unwrap().take().unwrap().same.unwrap();
        assert_eq!((got.waits, got.timeouts), (3,1));
        assert_eq!(got.longest, got.single.max(got.sleep).max(got.multi));
        assert!(got.single >= 4_000 && got.sleep > 0);
        drop(next);
        blocked(token, 1, 12345, false);
        assert_eq!(INTERVAL.get().waits, 0);
        // Carry a known producer and both sites through the real peak drain.
        use crate::framewaits::wake;
        let result = wake::observe(1, 1, || 123, || [10,11], || {
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(8));
                wake::signal(123, 2, || [40,42], || 1)
            }).join().unwrap();
            0
        });
        assert_eq!(result, 0);
        let _next = open(Place::Queue).unwrap();
        let got = GAP.lock().unwrap().take().unwrap().same.unwrap();
        let mut record = String::new();
        got.detail.append(&mut record);
        assert!(record.contains("gap_caller=10 gap_parent=11 gap_wake=2 gap_wake_state=1"));
        assert!(record.contains("gap_sender=40 gap_sender_parent=42"));
        assert!(got.longest >= 4_000);
    }

    #[test]
    fn gap_waits_belong_only_to_the_worker_that_just_finished() {
        let token = (13u64 << TIME_BITS) | 77;
        assert_eq!(idle_token(13, token), Some(token));
        assert_eq!(idle_token(14, token), None);
        assert_eq!(idle_token(0, 77), None);
        assert_eq!(idle_token(13, token | BUSY), None);
        let mut span = Interval::default();
        charge(&mut span, 1, 350, true);
        charge(&mut span, 4, 68_000, false);
        charge(&mut span, 0, 1_500, false);
        charge(&mut span, 1, 150, false);
        assert_eq!((span.sleep, span.single, span.multi), (1500, 500, 68000));
        assert_eq!((span.longest, span.objects, span.waits, span.timeouts), (68000, 4, 4, 1));
        assert_eq!(Interval::default().waits, 0);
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
    fn buffer_size_follows_the_slowest_batch_without_wrapping() {
        let peak = upload_peak(7000, 13, 1025).max(upload_peak(6999, usize::MAX, u64::MAX));
        assert_eq!((peak >> 40, (peak >> 20) & FIELD, peak & FIELD), (7000, 13, 2));
        assert!(upload_peak(7000, 14, 0) > peak);
        assert_eq!(upload_peak(u64::MAX, usize::MAX, u64::MAX), u64::MAX);
        TextureClock(None).buffer_batch(1, || panic!("disabled"), None);
        TextureClock(Some(1)).buffer_batch(0, || panic!("empty"), None);
    }

    #[test]
    fn unavailable_cycles_remain_unknown_and_unrequested_queries_are_skipped() {
        assert_eq!(elapsed_cycles(None, || panic!("disabled")), None);
        assert_eq!(elapsed_cycles(Some(10), || None), None);
        assert_eq!(elapsed_cycles(Some(10), || Some(9)), None);
        assert_eq!(elapsed_cycles(Some(10), || Some(40)), Some(30));
        let mut b = BatchDetail::begin(&TextureClock(Some(1)), 5, 1024).unwrap();
        b.recording();
        b.emitted(&TextureClock(None));
        if let (Some(emit), Some(total)) = (b.emit_cycles, elapsed_cycles(b.cycles, thread_cycles)) {
            assert!(emit <= total);
        }
    }

    #[test]
    fn one_buffer_sample_owns_all_its_timings_and_counts() {
        assert!(BatchDetail::begin(&TextureClock(None), 7, 7000).is_none());
        assert!(BatchDetail::begin(&TextureClock(Some(1)), 7, 1023).is_none());
        let mut peak = BatchPeak::EMPTY;
        let mut detail = BatchDetail { submission: 13, ..BatchDetail::EMPTY };
        detail.closed(&TextureClock(None), &[6010, 1000000, 42, 20000, 1, 50]);
        peak.offer(upload_peak(43000, 6509, 50000), detail);
        peak.offer(upload_peak(41000, 6922, 70000), BatchDetail::EMPTY);
        let got = std::mem::take(&mut peak);
        assert_eq!((got.detail.submission, got.detail.heap, got.detail.commands), (13, 6010, 6053));
        assert_eq!((got.key >> 20) & FIELD, 6509);
        assert_eq!(peak.key, 0);
    }

    #[test]
    fn mirror_count_follows_the_slowest_batch() {
        let mut best = None;
        let expected = crate::descriptor::MirrorStats { contended: 2, stripe_us: 5300, ..Default::default() };
        offer_mirror(&mut best, mirror_peak(5000, 2000), Default::default());
        offer_mirror(&mut best, mirror_peak(6000, 3), expected);
        offer_mirror(&mut best, mirror_peak(4000, 99), Default::default());
        let (paired, detail) = best.take().unwrap();
        assert_eq!((paired >> 32, paired as u32), (6000, 3));
        assert_eq!(detail, expected);
        assert!(best.is_none());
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
