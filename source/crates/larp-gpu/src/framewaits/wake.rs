//! In 548 a blocking wait consumed almost the whole peak gap in 37 busy
//! windows. Only one worker can own the interval between two submissions.
//! Observe one exact handle for that interval. Never poll, duplicate, borrow
//! the object past the call, or hold the probe lock across a Windows call.
//! A matching signal is evidence of a candidate, not proof of causality.
//! Aliased handles, OS completions and external callers may be invisible.

use crate::submitzones::slow;
use std::sync::{Mutex, atomic::{AtomicU16, AtomicU64, AtomicUsize, Ordering::{Acquire, AcqRel, Release}}};
use std::time::Instant;
use windows_sys::Win32::Foundation::{GetLastError, SetLastError, WAIT_OBJECT_0, WAIT_TIMEOUT};

const SAMPLE_US: u64 = 4_000;
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static WATCH: Mutex<Option<Watch>> = Mutex::new(None);

// Run 550: the sender entered ReleaseSemaphore late. A worker token is
// not a job description. Count actual command-list resets on that thread
// and sample cycles only on matched, long semaphore waits. A sender span
// runs between two signal entries, not from the waiting thread's entry.
// Never carry a handle or a captured stack between observations.
#[derive(Clone, Copy)]
struct SenderStart {
    at: Instant,
    cycles: Option<u64>,
    frame: u64,
}

#[derive(Clone, Copy, Default, Debug)]
struct SenderSpan {
    elapsed: u64,
    cycles: Option<u64>,
    resets: u64,
    waited: u64,
    frames: u64,
    longest: SenderWait,
}

thread_local! {
    static PREVIOUS: std::cell::Cell<Option<SenderStart>> = const { std::cell::Cell::new(None) };
    static RESETS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static WAITED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static FOLLOW: std::cell::Cell<u16> = const { std::cell::Cell::new(0) };
    static LONGEST: std::cell::Cell<SenderWait> = const { std::cell::Cell::new(SenderWait::EMPTY) };
}

#[inline]
pub(crate) fn list_reset() {
    if crate::cardzones::times() {
        RESETS.set(RESETS.get().saturating_add(1));
        if ELIGIBLE.get() { activity(None, || [0; 2]); }
    }
}

fn snapshot(next: SenderStart) -> Option<SenderSpan> {
    FOLLOW.set(0);
    let longest = LONGEST.replace(SenderWait::EMPTY);
    let resets = RESETS.replace(0);
    let waited = WAITED.replace(0);
    let old = PREVIOUS.replace(Some(next))?;
    let elapsed = next.at.checked_duration_since(old.at)?.as_micros() as u64;
    let frames = next.frame.checked_sub(old.frame)?;
    let cycles = old.cycles.zip(next.cycles).and_then(|(a, b)| b.checked_sub(a));
    Some(SenderSpan { elapsed, cycles, resets, waited, frames, longest })
}

// Run 551: the semaphore sender itself spent most of the interval in
// object waits. Follow only the thread whose preceding long signal was
// confirmed. The longest wait can start before the submission gap.
#[derive(Clone, Copy, Default, Debug)]
struct SenderWait {
    us: u64,
    start_us: u64,
    objects: u32,
    api: u8,
    result: u32,
    caller: [u32; 2],
    source: Source,
}

impl SenderWait {
    const EMPTY: Self = Self {
        us: 0, start_us: 0, objects: 0, api: 0, result: 0, caller: [0; 2],
        source: Source { before: 0, worker: 0, kind: 0, state: 0, sites: [0; 2], producer: None, context: None },
    };
}

#[derive(Clone, Copy, Default, Debug)]
struct Source {
    before: u64,
    worker: u16,
    kind: u8,
    state: u8,
    sites: [u32; 2],
    producer: Option<Producer>,
    context: Option<(u32, u64)>,
}

// 552: in ten of seventeen long gaps the sender waited on an event.
// Only a thread which has signalled a matched, long wait is eligible.
// Sample its next observed activity inside a *single* follow generation.
// In 553, 23 of 28 long event gaps lacked a producer reset or wrapped
// object wait. Reuse existing draw and Sleep timestamps on these workers.
// No OS thread handle, polling or extrapolation over an unseen prefix.
#[derive(Clone, Copy, Default, Debug)]
struct Producer {
    covered_us: u32,
    waited_us: u32,
    longest_us: u32,
    result: u32,
    calls: u32,
    resets: u32,
    cycle_us: u32,
    cycles: Option<u64>,
    draws: u32,
    sleeps: u32,
    sleep_us: u32,
    lead: Lead,
    starts: Option<DrawStarts>,
    before_draw: BeforeDraw,
    api: u8,
    sites: [u32; 2],
}

#[derive(Clone, Copy, Default)]
struct Activity {
    id: u64,
    first: u64,
    last: u64,
    waited_ns: u64,
    sleep_ns: u64,
    cycles: Option<(u64, u64)>,
    sample: Producer,
}

thread_local! {
    // A generation-tagged count keeps the per-draw path out of Activity.
    static DRAWS: std::cell::Cell<(u64, u32, u64)> = const { std::cell::Cell::new((0, 0, 0)) };
    static LAST_POINT: std::cell::Cell<Option<(u64, u64)>> = const { std::cell::Cell::new(None) };
    static LAST_SAMPLE: std::cell::Cell<Option<(u64, u64)>> = const { std::cell::Cell::new(None) };
    static ELIGIBLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static ACTIVITY: std::cell::Cell<Option<Activity>> = const { std::cell::Cell::new(None) };
}

// XTaskQueue delivery happens after any requested delay. Keep the callback
// boundary exact even for direct dispatch, nested callbacks and cancellation.
// The engine can also dispatch private jobs without crossing this API.
#[derive(Clone,Copy)]
struct Job { ready:u64, start:u64 }
#[derive(Default,Clone,Copy,Debug)]
struct BeforeDraw {
    queue:Option<(u32,u32)>,
    resumed:Option<(u32,u32,Option<u64>)>,
    command:Option<(u32,Option<u64>)>,
    spans:ListSpans,
}
thread_local! {
    static JOB:std::cell::Cell<Option<Job>>=const{std::cell::Cell::new(None)};
    static RESUMED:std::cell::Cell<Option<(u64,u64,Option<u64>)>>=const{std::cell::Cell::new(None)};
    static COMMAND:std::cell::Cell<Option<(u64,u64,Option<u64>)>>=const{std::cell::Cell::new(None)};
    static LIST_SPANS:std::cell::Cell<ListSpans>=const{std::cell::Cell::new(ListSpans::ZERO)};
    static ENTERED:std::cell::Cell<u64>=const{std::cell::Cell::new(0)};
}
static JOBS:[AtomicU64;5]=[const{AtomicU64::new(0)};5];

/// Timestamp at the port's ready boundary, excluding intentional delay.
pub fn assigned() -> Option<u64> {
    crate::cardzones::times().then(super::now)
}
/// Guard is local to this thread, including nested queue dispatch.
pub fn callback<T>(ready:Option<u64>, f:impl FnOnce()->T) -> T {
    struct Restore(Option<Job>);
    impl Drop for Restore { fn drop(&mut self) { JOB.set(self.0); } }
    if ready.is_none() && JOB.get().is_none() {return f()}
    let inner=ready.map(|ready| {
        let start=super::now();
        JOBS[0].fetch_add(1,std::sync::atomic::Ordering::Relaxed);
        Job{ready,start}
    });
    let _restore=Restore(JOB.replace(inner));
    f()
}
fn first_job(now:u64)->Option<(u32,u32)> {
    let job=JOB.take()?;
    let queue=micros(job.start.checked_sub(job.ready)?);
    let build=micros(now.checked_sub(job.start)?);
    use std::sync::atomic::Ordering::Relaxed;
    JOBS[1].fetch_add(1,Relaxed);
    JOBS[2].fetch_add(queue.into(),Relaxed);
    JOBS[3].fetch_add(build.into(),Relaxed);
    JOBS[4].fetch_max(u64::from(queue)+u64::from(build),Relaxed);
    Some((queue,build))
}
pub(super) fn report_jobs(){
    let [callbacks,draw_jobs,queue_us,build_us,peak_us]=JOBS.each_ref().map(|v|v.swap(0,std::sync::atomic::Ordering::Relaxed));
    tracing::info!(target:"larp_gpu::host",callbacks,draw_jobs,queue_us,build_us,peak_us,"VIVI ready to draw");
}
// An object wait's successful return is a timing landmark, not proof
// that it assigned a job. Consume on the next draw even outside a watch.
fn before_draw(since:u64,now:u64,resume:Option<(u64,u64,Option<u64>)>,
    cmd:Option<(u64,u64,Option<u64>)>, id:u64, cycles:Option<u64>) -> BeforeDraw {
    let spent=|start:Option<u64>|cycles?.checked_sub(start?);
    let resumed=resume.and_then(|(start,end,c)|{
        let delay=now.checked_sub(end)?;
        if delay>1_000_000_000 || end<since {return None}
        Some((micros(end.checked_sub(start)?),micros(delay),spent(c)))
    });
    let command=cmd.and_then(|(generation,at,c)|{
        if generation!=id || at<since {return None}
        Some((micros(now.checked_sub(at)?),spent(c)))
    });
    let spans=LIST_SPANS.get();
    let spans=if spans.id==id && command.is_some(){spans}else{ListSpans::ZERO};
    BeforeDraw{queue:None,resumed,command,spans}
}
// Charge only outermost with_state_raw calls completed before the draw.
// The unaccounted interval can include engine work, other APIs or a
// descheduled thread. A lock interval includes the time to acquire it.
#[derive(Default,Debug,Clone,Copy)]
struct ListSpans { id:u64, inside:u64, acquire:u64, max:u64, calls:u32, nested:bool }
impl ListSpans {
    const ZERO:Self=Self{id:0,inside:0,acquire:0,max:0,calls:0,nested:false};
    fn finish(&mut self,start:u64,locked:u64,done:u64) {
        self.nested=false;
        let elapsed=done.saturating_sub(start);
        self.inside=self.inside.saturating_add(elapsed);
        self.max=self.max.max(elapsed);
        self.calls=self.calls.saturating_add(1);
        self.acquire=self.acquire.saturating_add(locked.saturating_sub(start).min(elapsed));
    }
}
#[inline]
pub(crate) fn command() -> u64 {
    if !ELIGIBLE.get() {return 0;}
    let phase=PHASE.load(Acquire);
    if phase & MASK != ARMED || ENTERED.get()==phase {return 0;}
    let id=phase & !MASK;
    if DRAWS.get().0==id {ENTERED.set(phase);return 0;}
    start_command(id)
}
#[cold]
#[inline(never)]
fn start_command(id:u64)->u64 {
    let mut state=LIST_SPANS.get();
    if state.nested {return 0;}
    let now=super::now().max(1);
    if state.id!=id {
        state=ListSpans{id,..ListSpans::ZERO};
        COMMAND.set(Some((id,now,preserving_cycles())));
    }
    state.nested=true;
    LIST_SPANS.set(state);
    now
}
#[cold]
#[inline(never)]
pub(crate) fn acquired()->u64 { super::now() }
#[cold]
#[inline(never)]
pub(crate) fn returned(start:u64,locked:u64) {
    let done=super::now();
    let mut state=LIST_SPANS.get();
    state.finish(start,locked,done);
    LIST_SPANS.set(state);
}
#[test]
fn scopes_never_cross_prior_command_samples() {
    let mut s=ListSpans{id:8,..ListSpans::ZERO};
    s.finish(1_000,1_500,2_800);
    s.finish(5_000,5_300,5_500);
    assert_eq!((s.inside,s.acquire,s.max,s.calls),(2300,800,1800,2));
    LIST_SPANS.set(s);
    assert_eq!(before_draw(1000,7000,None,Some((8,1000,None)),8,None).spans.inside,2300);
    assert_eq!(before_draw(1000,7000,None,Some((16,1000,None)),16,None).spans.inside,0);
    LIST_SPANS.set(ListSpans::ZERO);
}
#[test]
fn scopes_never_cross_callback_or_generation() {
    let start=super::now();
    callback(Some(start),||{
        callback(None,||assert!(first_job(super::now()).is_none()));
        callback(Some(start),||assert!(first_job(super::now()).is_some()));
        assert!(first_job(super::now()).is_some());
        assert!(first_job(super::now()).is_none());
    });
    assert!(JOB.get().is_none());
    let samples=before_draw(2000,9000,Some((1000,3000,Some(8))),Some((8,4000,Some(10))),8,Some(18));
    assert_eq!(samples.resumed,Some((2,6,Some(10))));
    assert_eq!(samples.command,Some((5,Some(8))));
    let stale=before_draw(2000,9000,Some((1000,1500,None)),Some((16,4000,None)),8,None);
    assert!(stale.resumed.is_none() && stale.command.is_none());
}

fn micros(ns: u64) -> u32 {
    (ns / 1000).min(u32::MAX as u64) as u32
}

// Run 554: the worker signalling an event often recorded its first draw
// over 60 ms into the wait. Were any other producers already drawing?
// Publish one timestamp per eligible worker per watch, using the clock
// already read by the draw timeline. No per-draw store to a shared line.
// Ids are unique, with the low three bits reserved for the watch phase.
// Ignore out-of-range ids and delays rather than aliasing an old sample.
const DRAW_BITS: u32 = 24;
const DRAW_MASK: u64 = (1 << DRAW_BITS) - 1;
static STARTS: [AtomicU64; 32] = [const { AtomicU64::new(0) }; 32];

#[derive(Clone, Copy, Debug)]
struct DrawStarts {
    own_us: u32,
    peer_us: u32,
    peers: u8,
}

fn publish_draw(slots: &[AtomicU64], worker: u16, id: u64, elapsed_us: u64) {
    let Some(slot) = slots.get(usize::from(worker.wrapping_sub(1))) else { return };
    if id >> 3 > u64::MAX >> DRAW_BITS || elapsed_us >= DRAW_MASK { return; }
    slot.store(((id >> 3) << DRAW_BITS) | (elapsed_us + 1), Release);
}

fn draw_starts(slots: &[AtomicU64], worker: u16, id: u64, before: u64) -> Option<DrawStarts> {
    let mut own = None;
    let mut first = u32::MAX;
    let mut peers = 0u8;
    for (i, slot) in slots.iter().enumerate() {
        let word = slot.load(Acquire);
        if word == 0 || word >> DRAW_BITS != id >> 3 { continue; }
        let us = (word & DRAW_MASK) - 1;
        if us > before { continue; }
        if i + 1 == usize::from(worker) {
            own = Some(us as u32);
        } else {
            first = first.min(us as u32);
            peers = peers.saturating_add(1);
        }
    }
    Some(DrawStarts { own_us: own?, peer_us: first, peers })
}

// An upper bound on cycles spent before this worker's first cycle sample.
// Reuse the nearest preceding same-thread sample or qualifying signal.
// Always expose how much of that interval precedes the watch. A previous
// sample may include another job and is never added to measured coverage.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Lead {
    prior_us: u32,
    lead_us: u32,
    cycles: u64,
}

fn lead(previous: Option<(u64, u64)>, since: u64, now: u64, cycles: u64) -> Option<Lead> {
    let (start, prior) = previous?;
    if cycles == u64::MAX || now.checked_sub(start)? > 1_000_000_000 { return None; }
    Some(Lead { prior_us: micros(since.checked_sub(start)?), lead_us: micros(now.checked_sub(since)?),
        cycles: cycles.checked_sub(prior)? })
}

impl Activity {
    fn observe(&mut self, since: u64, now: u64, wait: Option<(u64, u8, u32)>,
               sites: impl FnOnce() -> [u32; 2], cycles: impl FnOnce() -> Option<u64>) {
        if let Some((start, api, result)) = wait {
            // A wait can predate the watch, or return after a new one began.
            let ns = now.saturating_sub(start.max(since).max(self.last));
            self.waited_ns = self.waited_ns.saturating_add(ns);
            self.sample.calls = self.sample.calls.saturating_add(1);
            if micros(ns) > self.sample.longest_us {
                self.sample.longest_us = micros(ns);
                self.sample.api = api;
                self.sample.result = result;
                if ns >= SAMPLE_US * 1000 { self.sample.sites = sites(); }
            }
        } else {
            self.sample.resets = self.sample.resets.saturating_add(1);
        }
        self.tick(since, now, cycles);
    }

    fn sleep(&mut self, since: u64, began: u64, now: u64, cycles: impl FnOnce() -> Option<u64>) {
        let ns = now.saturating_sub(began.max(since).max(self.last));
        self.sleep_ns = self.sleep_ns.saturating_add(ns);
        self.sample.sleeps = self.sample.sleeps.saturating_add(1);
        self.tick(since, now, cycles);
    }

    fn tick(&mut self, since: u64, now: u64, cycles: impl FnOnce() -> Option<u64>) {
        self.last = now;
        // One cycle baseline at most per watched generation and producer,
        // only after the watch is slow. It covers a suffix of the interval.
        if self.cycles.is_none() && now.saturating_sub(since) >= SAMPLE_US * 1000 {
            let value = cycles();
            let old = LAST_SAMPLE.replace(value.map(|n| (now, n)));
            let previous = old.max(LAST_POINT.get());
            let value = value.unwrap_or(u64::MAX);
            self.sample.lead = lead(previous, since, now, value).unwrap_or_default();
            self.cycles = Some((now, value));
        }
    }

    fn finish(mut self, id: u64, now: u64, cycles: impl FnOnce() -> Option<u64>) -> Option<Producer> {
        if self.id != id || now < self.last || self.first >= now { return None; }
        self.sample.covered_us = micros(now - self.first);
        self.sample.waited_us = micros(self.waited_ns);
        self.sample.sleep_us = micros(self.sleep_ns);
        let (generation, draws, _) = DRAWS.get();
        if generation == id { self.sample.draws = draws; }
        if let Some((start, before)) = self.cycles && before != u64::MAX {
            self.sample.cycles = cycles().and_then(|n| n.checked_sub(before));
            self.sample.cycle_us = micros(now - start);
        }
        Some(self.sample)
    }
}

// The first draw and the first draw past the sampling threshold can
// extend coverage. All other draws only increment a thread-local count.
#[inline]
pub(super) fn draw(now: u64) {
    let job=if JOB.get().is_some(){first_job(now)}else{None};
    if !ELIGIBLE.get() { return; }
    let resume=RESUMED.take();
    let phase = PHASE.load(Acquire);
    if phase & MASK != ARMED { return; }
    let id = phase & !MASK;
    let (generation, count, deadline) = DRAWS.get();
    let count = if id == generation { count.saturating_add(1) } else { 1 };
    if generation == id && now < deadline {
        DRAWS.set((id, count, deadline));
        return;
    }
    sample_draw(phase, now, count, job, resume);
}

// Keep the larger Activity copy and optional cycle query out of the
// code and stack frame shared by every draw and dispatch.
#[cold]
#[inline(never)]
fn sample_draw(phase: u64, now: u64, count: u32, job:Option<(u32,u32)>, resume:Option<(u64,u64,Option<u64>)>) {
    let id = phase & !MASK;
    let since = FOLLOW_START.load(Acquire);
    if now < since || PHASE.load(Acquire) != phase { return; }
    if count == 1 { publish_draw(&STARTS, slow::worker(), id, (now - since) / 1000); }
    let mut span = ACTIVITY.get().filter(|s| s.id == id)
        .unwrap_or(Activity { id, first: now, ..Default::default() });
    if count==1 {
        let cmd=COMMAND.take();
        let cycles=if cmd.is_some() || resume.is_some(){preserving_cycles()}else{None};
        span.sample.before_draw=before_draw(since,now,resume,cmd,id,cycles);
        span.sample.before_draw.queue=job;
    }
    span.tick(since, now, preserving_cycles);
    DRAWS.set((id, count, if span.cycles.is_some() { u64::MAX } else { since.saturating_add(SAMPLE_US * 1000) }));
    ACTIVITY.set(Some(span));
}

fn preserving_cycles() -> Option<u64> {
    // SAFETY: the query and both error accesses run on this worker.
    unsafe {
        let saved = GetLastError();
        let cycles = slow::thread_cycles();
        SetLastError(saved);
        cycles
    }
}

#[inline]
pub(super) fn slept(began: Instant, returned: Instant) {
    if !ELIGIBLE.get() { return; }
    let phase = PHASE.load(Acquire);
    if phase & MASK != ARMED { return; }
    let id = phase & !MASK;
    let since = FOLLOW_START.load(Acquire);
    let origin = super::origin();
    let start = began.saturating_duration_since(origin).as_nanos() as u64;
    let now = returned.saturating_duration_since(origin).as_nanos() as u64;
    if now <= since || PHASE.load(Acquire) != phase { return; }
    let mut span = ACTIVITY.get().filter(|s| s.id == id)
        .unwrap_or(Activity { id, first: start.max(since), ..Default::default() });
    span.sleep(since, start, now, preserving_cycles);
    ACTIVITY.set(Some(span));
}

// A worker may run an entire job without returning to any observed API.
// Retain just its previous qualifying signal, with a one second freshness
// bound. Its cycle delta includes work before this watch and is reported
// separately. It never counts as measured producer coverage.
fn context(since: u64, now: u64, cycles: Option<u64>) -> Option<(u32, u64)> {
    let (start, prior) = LAST_POINT.replace(cycles.map(|n| (now, n)))?;
    let elapsed = now.checked_sub(start)?;
    if start > since || elapsed > 1_000_000_000 { return None; }
    Some((micros(elapsed), cycles?.checked_sub(prior)?))
}

#[inline]
fn activity(wait: Option<(u64, u8, u32)>, sites: fn() -> [u32; 2]) {
    let phase = PHASE.load(Acquire);
    if phase & MASK != ARMED { return; }
    let id = phase & !MASK;
    let current = ACTIVITY.get().filter(|span| span.id == id);
    // Once cycle sampling has started, resets only need a local increment.
    // A concurrent retirement discards this generation on the next read.
    if wait.is_none() && let Some(mut span) = current && span.cycles.is_some() {
        span.sample.resets = span.sample.resets.saturating_add(1);
        ACTIVITY.set(Some(span));
        return;
    }
    let since = FOLLOW_START.load(Acquire);
    // SAFETY: restore the same thread's error after clock and stack sampling.
    let saved = unsafe { GetLastError() };
    let now = super::now();
    if now >= since && PHASE.load(Acquire) == phase {
        let first = wait.map_or(now, |(start, _, _)| start.max(since).min(now));
        let mut span = current.unwrap_or(Activity { id, first, ..Default::default() });
        span.observe(since, now, wait, sites, slow::thread_cycles);
        ACTIVITY.set(Some(span));
    }
    // SAFETY: same thread, including when the observed wait failed.
    unsafe { SetLastError(saved) };
}

// One independent slot. The low bits are idle, publishing, armed,
// one signal, or ambiguous. A new generation on every retirement prevents
// a returning signal from updating a later wait on a recycled handle.
// Short waits never take a mutex. Contention drops attribution.
static LAST_SENDER: AtomicU16 = AtomicU16::new(0);
static FOLLOW_KEY: AtomicUsize = AtomicUsize::new(0);
static FOLLOW_START: AtomicU64 = AtomicU64::new(0);
static PHASE: AtomicU64 = AtomicU64::new(0);
static SOURCE: Mutex<Option<(u64, Source)>> = Mutex::new(None);
const MASK: u64 = 7;
const ARMED: u64 = 2;
const SEEN: u64 = 3;
const AMBIGUOUS: u64 = 4;

fn following() -> bool {
    let worker = FOLLOW.get();
    worker != 0 && worker == LAST_SENDER.load(Acquire)
}

fn arm_sender(key: usize) -> Option<u64> {
    if key == 0 { return None; }
    let id = PHASE.load(Acquire);
    if id & MASK != 0 || id > u64::MAX - 8
        || PHASE.compare_exchange(id, id + 1, AcqRel, Acquire).is_err()
    { return None; }
    FOLLOW_START.store(super::now(), Release);
    PHASE.store(id + ARMED, Release);
    FOLLOW_KEY.store(key, Release);
    Some(id)
}

fn follow_signal(key: usize, kind: u8, sites: fn() -> [u32; 2], shared: bool, now: u64) -> Option<u64> {
    let phase = PHASE.load(Acquire);
    let id = phase & !MASK;
    if !matches!(phase & MASK, ARMED | SEEN) || FOLLOW_KEY.load(Acquire) != key { return None; }
    let since = FOLLOW_START.load(Acquire);
    let before = now.checked_sub(since)? / 1000;
    if shared || phase & MASK == SEEN ||
        PHASE.compare_exchange(id + ARMED, id + SEEN, AcqRel, Acquire).is_err()
    {
        if shared {
            let _ = PHASE.compare_exchange(id + ARMED, id + AMBIGUOUS, AcqRel, Acquire);
        }
        let _ = PHASE.compare_exchange(id + SEEN, id + AMBIGUOUS, AcqRel, Acquire);
        return None;
    }
    if before < SAMPLE_US { return None; }
    let cycles = slow::thread_cycles();
    let worker = slow::worker();
    let mut producer = ACTIVITY.get().and_then(|span| span.finish(id, now, || cycles));
    if let Some(p) = &mut producer && p.draws != 0 {
        p.starts = draw_starts(&STARTS, worker, id, before);
    }
    let context = if matches!(kind, 1 | 2) {
        ELIGIBLE.set(true);
        context(since, now, cycles).filter(|_| producer.is_none())
    } else { None };
    let source = Source { before, worker, kind, state: 2, sites: sites(), producer, context };
    let mut slot = SOURCE.try_lock().ok()?;
    if PHASE.load(Acquire) != id + SEEN { return None; }
    *slot = Some((id, source));
    Some(id)
}

fn complete_signal(id: u64, result: i32) {
    if let Ok(mut slot) = SOURCE.try_lock()
        && let Some((generation, source)) = slot.as_mut()
        && *generation == id
    {
        source.state = if result == 0 { 3 } else { 1 };
    }
}

fn finish_sender(id: u64, result: u32, us: u64) -> Source {
    FOLLOW_KEY.store(0, Release);
    let phase = PHASE.swap(id + 8, AcqRel);
    if us < SAMPLE_US || result != WAIT_OBJECT_0 || phase == id + ARMED {
        return Source::default();
    }
    if phase == id + SEEN && let Ok(slot) = SOURCE.try_lock()
        && let Some((generation, source)) = *slot
        && generation == id && source.before <= us
    {
        return source;
    }
    Source { state: 4, ..Default::default() }
}

fn record_sender(mut sample: SenderWait, began: Instant, sites: impl FnOnce() -> [u32; 2]) {
    if sample.us >= SAMPLE_US && sample.us > LONGEST.get().us {
        let Some(previous) = PREVIOUS.get() else { return };
        let Some(offset) = began.checked_duration_since(previous.at) else { return };
        sample.start_us = offset.as_micros() as u64;
        sample.caller = sites();
        LONGEST.set(sample);
    }
}

#[inline]
fn sender_wait(objects: u32, api: u8, key: impl FnOnce() -> usize, sites: fn() -> [u32; 2],
               wait: impl FnOnce() -> u32) -> u32 {
    if PREVIOUS.get().is_none() { return wait(); }
    // SAFETY: protect the incoming last-error slot around the timestamp.
    let incoming = unsafe { GetLastError() };
    let follow = following();
    let began = Instant::now();
    let id = if follow && objects == 1 && matches!(api, 1 | 2) { arm_sender(key()) } else { None };
    // SAFETY: same calling thread.
    unsafe { SetLastError(incoming) };
    let result = wait();
    // SAFETY: same thread as the wrapped non-alertable wait.
    let error = unsafe { GetLastError() };
    let us = began.elapsed().as_micros() as u64;
    WAITED.set(WAITED.get().saturating_add(us));
    if follow {
        let source = id.map(|id| finish_sender(id, result, us)).unwrap_or_default();
        record_sender(SenderWait { us, objects, api, result, source, ..Default::default() }, began, sites);
    }
    // SAFETY: preserve the wrapped call's last error.
    unsafe { SetLastError(error) };
    result
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Detail {
    api: u8,
    result: u32,
    caller: [u32; 2],
    wake: u8,
    worker: u16,
    sender: [u32; 2],
    span: Option<SenderSpan>,
    before: u64,
    after: u64,
    // 0 unseen, 1 succeeded, 2 racing return, 3 failed, 4 ambiguous.
    state: u8,
}

impl Detail {
    pub(crate) fn append(self, line: &mut String) {
        use std::fmt::Write;
        if self.api == 0 { return; }
        let _ = write!(line, " gap_api={} gap_result={} gap_caller={} gap_parent={} gap_wake={} gap_wake_state={} gap_waker={} gap_sender={} gap_sender_parent={} gap_before_us={} gap_after_us={}",
            self.api, self.result, self.caller[0], self.caller[1], self.wake, self.state,
            self.worker, self.sender[0], self.sender[1], self.before, self.after);
        if matches!(self.state, 1 | 2) && let Some(s) = self.span {
            let _ = write!(line, " sender_span_us={} sender_cycles={} sender_resets={} sender_object_wait_us={} sender_frames={}",
                s.elapsed, s.cycles.map_or(-1, |v| v as i64), s.resets, s.waited, s.frames);
            let w = s.longest;
            if w.us != 0 {
                let src = w.source;
                let _ = write!(line, " sender_longest_us={} sender_objects={} sender_api={} sender_result={} sender_caller={} sender_parent={} sender_wake={} sender_wake_state={} sender_waker={} sender_source={} sender_source_parent={} sender_before_us={} sender_wait_start_us={}",
                    w.us, w.objects, w.api, w.result, w.caller[0], w.caller[1], src.kind,
                    src.state, src.worker, src.sites[0], src.sites[1], src.before, w.start_us);
                if src.state == 1 && let Some(p) = src.producer {
                    let _ = write!(line, " sender_producer_us={} sender_producer_wait_us={} sender_producer_calls={} sender_producer_resets={} sender_producer_longest_us={} sender_producer_api={} sender_producer_result={} sender_producer_caller={} sender_producer_parent={} sender_producer_cycle_us={} sender_producer_cycles={}",
                        p.covered_us, p.waited_us, p.calls, p.resets, p.longest_us, p.api, p.result, p.sites[0],
                        p.sites[1], p.cycle_us, p.cycles.map_or(-1, |v| v as i64));
                    let _ = write!(line, " sender_producer_draws={} sender_producer_sleeps={} sender_producer_sleep_us={}",
                        p.draws, p.sleeps, p.sleep_us);
                    if let Some(d) = p.starts {
                        let first = if d.peers == 0 { -1 } else { i64::from(d.peer_us) };
                        let _ = write!(line, " sender_draw_first_us={} sender_draw_peers={} sender_peer_first_us={}",
                            d.own_us, d.peers, first);
                    }
                    let b=p.before_draw;
                    if let Some((queue,build))=b.queue {
                        let _=write!(line," sender_job_queue_us={queue} sender_job_build_us={build}");
                    }
                    if let Some((wait,delay,c))=b.resumed {
                        let _=write!(line," sender_resume_wait_us={wait} sender_resume_draw_us={delay} sender_resume_cycles={}",c.map_or(-1,|v|v as i64));
                    }
                    if let Some((delay,c))=b.command {
                        let _=write!(line," sender_command_draw_us={delay} sender_command_cycles={}",c.map_or(-1,|v|v as i64));
                    }
                    if b.spans.calls>0 {
                        let s=b.spans;
                        let _=write!(line," sender_list_calls={} sender_list_us={} sender_list_acquire_us={} sender_list_max_us={}",
                            s.calls,micros(s.inside),micros(s.acquire),micros(s.max));
                    }
                    if p.lead.lead_us > 0 {
                        let _ = write!(line, " sender_prior_us={} sender_lead_us={} sender_lead_cycles={}",
                            p.lead.prior_us, p.lead.lead_us, p.lead.cycles);
                    }
                } else if src.state == 1 && let Some((elapsed, cycles)) = src.context {
                    let _ = write!(line, " sender_context_us={elapsed} sender_context_cycles={cycles}");
                }
            }
        }
    }
}

struct Watch {
    key: usize,
    since: Instant,
    detail: Detail,
}

fn arm(key: usize, since: Instant) -> bool {
    if key == 0 { return false; }
    let mut slot = WATCH.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_some() { return false; }
    *slot = Some(Watch { key, since, detail: Detail::default() });
    ACTIVE.store(key, Release);
    true
}

fn finish(result: u32, us: u64) -> Detail {
    let mut slot = WATCH.lock().unwrap_or_else(|e| e.into_inner());
    ACTIVE.store(0, Release);
    if let Some(w) = slot.take()
        && result == WAIT_OBJECT_0 && w.detail.state != 0 && w.detail.before <= us
    {
        return Detail { after: us - w.detail.before, ..w.detail };
    }
    Detail::default()
}

/// Blocking, non-alertable waits only. Defer reading a multiple-wait array
/// until it is actually needed. Resolve image offsets after returning.
#[inline]
pub fn observe(objects: u32, api: u8, key: impl FnOnce() -> usize, sites: fn() -> [u32; 2],
               wait: impl FnOnce() -> u32) -> u32 {
    if objects == 0 || super::INSIDE.get() { return wait(); }
    let wait = || {
        if !ELIGIBLE.get() { return wait(); }
        // SAFETY: preserve the input error even if the clock initialises.
        let saved = unsafe { GetLastError() };
        let began = super::now();
        // SAFETY: same calling thread, before forwarding the original call.
        unsafe { SetLastError(saved) };
        let result = wait();
        if result.wrapping_sub(WAIT_OBJECT_0)<objects {
            let returned=super::now();
            let cycles=if returned.saturating_sub(began)>=50_000 || PHASE.load(Acquire)&MASK==ARMED {
                preserving_cycles()
            } else { None };
            RESUMED.set(Some((began,returned,cycles)));
        } else { RESUMED.set(None); }
        activity(Some((began, api, result)), sites);
        result
    };
    let Some(token) = slow::idle() else { return sender_wait(objects, api, key, sites, wait) };
    // SAFETY: preserve the calling thread's last error across observation.
    let incoming = unsafe { GetLastError() };
    let handle = if objects == 1 { key() } else { 0 };
    let began = Instant::now();
    let armed = arm(handle, began);
    // SAFETY: restore the same thread's prior slot before entering the host.
    unsafe { SetLastError(incoming) };
    let result = wait();
    // SAFETY: the host's return and last-error slot belong to this thread.
    let error = unsafe { GetLastError() };
    let us = began.elapsed().as_micros() as u64;
    if PREVIOUS.get().is_some() { WAITED.set(WAITED.get().saturating_add(us)); }
    let mut detail = if armed { finish(result, us) } else { Detail::default() };
    detail.result = result;
    detail.api = api;
    if us >= SAMPLE_US && slow::idle() == Some(token) { detail.caller = sites(); }
    if us >= SAMPLE_US && following() && us > LONGEST.get().us {
        // If the sender has become the submission owner, reuse the original
        // observation instead of arming two watches on this wait.
        let source = Source { before: detail.before, worker: detail.worker, kind: detail.wake,
            state: detail.state, sites: detail.sender, producer: None, context: None };
        let sample = SenderWait { us, objects, api, result, source, ..Default::default() };
        record_sender(sample, began, || detail.caller);
    }
    slow::with_detail(token, objects, us, result == WAIT_TIMEOUT, detail);
    // SAFETY: restore only this thread's slot.
    unsafe { SetLastError(error) };
    result
}

/// 1 SetEvent, 2 ReleaseSemaphore, 3 ReleaseMutex, 4 fence bridge, 5 audio.
/// The normal path for all other handles is two atomic loads. No stack walk
/// on short waits. The timestamp is signal entry, not kernel delivery time.
#[inline]
pub fn signal(key: usize, kind: u8, sites: fn() -> [u32; 2], send: impl FnOnce() -> i32) -> i32 {
    if key == 0 { return send(); }
    let primary = ACTIVE.load(Acquire) == key;
    let follow = FOLLOW_KEY.load(Acquire) == key;
    if !primary && !follow { return send(); }
    // SAFETY: read the current thread's slot before profiling.
    let prior = unsafe { GetLastError() };
    let now = primary.then(Instant::now);
    let second = if follow { follow_signal(key, kind, sites, primary, super::now()) } else { None };
    let target = now.and_then(|now| {
        let slot = WATCH.lock().unwrap_or_else(|e| e.into_inner());
        slot.as_ref().filter(|w| w.key == key && w.since <= now).map(|w| (w.since, now))
    });
    if let Some((since, now)) = target {
        let before = now.duration_since(since).as_micros() as u64;
        let sender = if before >= SAMPLE_US { sites() } else { [0; 2] };
        let worker = slow::worker();
        let point = (kind == 2 && before >= SAMPLE_US).then(|| SenderStart {
            at: now, cycles: slow::thread_cycles(), frame: super::present_sequence(),
        });
        let mut slot = WATCH.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(w) = slot.as_mut().filter(|w| w.key == key && w.since == since) {
            if w.detail.state == 0 {
                // Advance only for a matching first candidate. A failed send
                // can still bound a span, so this is not a delivery interval.
                let span = point.and_then(snapshot);
                w.detail = Detail { before, wake: kind, sender, worker, span, state: 2, ..Default::default() };
            } else {
                w.detail.state = 4;
            }
        }
    }
    // SAFETY: restore only this thread's slot before calling Windows.
    unsafe { SetLastError(prior) };
    let result = send();
    // SAFETY: preserve the real result even for a failing signal.
    let error = unsafe { GetLastError() };
    if let Some(id) = second { complete_signal(id, result); }
    if let Some((since, _)) = target {
        let mut slot = WATCH.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(w) = slot.as_mut()
            && w.key == key && w.since == since && w.detail.state == 2
        {
            w.detail.state = if result == 0 { 3 } else { 1 };
            if result != 0 && kind == 2 && w.detail.before >= SAMPLE_US {
                LAST_SENDER.store(w.detail.worker, Release);
                FOLLOW.set(w.detail.worker);
            }
        }
    }
    // SAFETY: this is still the issuing thread.
    unsafe { SetLastError(error) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sender_producer_draw_starts_never_mix_generations_or_late_peers() {
        let slots = [const { AtomicU64::new(0) }; 5];
        publish_draw(&slots, 1, 0, 0);
        let first = draw_starts(&slots, 1, 0, 0).unwrap();
        assert_eq!((first.own_us, first.peers), (0, 0));
        publish_draw(&slots, 2, 8, 50_000);
        publish_draw(&slots, 3, 8, 9_000);
        publish_draw(&slots, 4, 8, 6_100);
        publish_draw(&slots, 5, 8, 52_001);
        publish_draw(&slots, 0, 8, 32);
        publish_draw(&slots, 6, 8, 18);
        publish_draw(&slots, 2, 8, DRAW_MASK);
        publish_draw(&slots, 3, 1 << 43, 22);
        let observed = draw_starts(&slots, 2, 8, 52_000).unwrap();
        assert_eq!((observed.own_us, observed.peers, observed.peer_us), (50_000, 2, 6_100));
        assert!(draw_starts(&slots, 1, 8, 52_000).is_none());
        assert!(draw_starts(&slots, 2, 16, u64::MAX).is_none());
        assert!(draw_starts(&slots, 5, 8, 52_000).is_none());
    }

    #[test]
    fn sender_producer_lead_separates_prior_cycles_from_observed_work() {
        let since = 11_000_000;
        let now = 61_000_000;
        let prior = Some((1_000_000, 15));
        assert!(lead(None, since, now, 42).is_none());
        assert!(lead(prior, since, now, 14).is_none());
        assert!(lead(prior, since, now, u64::MAX).is_none());
        assert!(lead(prior, since, 1_001_000_001, 42).is_none());
        assert!(lead(prior, 100, now, 42).is_none());
        assert!(lead(prior, since, 2_000_000, 42).is_none());
        LAST_POINT.set(prior);
        LAST_SAMPLE.set(Some((3_000_000, 20)));
        let mut work = Activity { id: 24, first: now, ..Default::default() };
        work.tick(since, now, || Some(42));
        work.tick(since, now + 1_000_000, || panic!());
        let mut p = work.finish(24, now + 2_000_000, || Some(49)).unwrap();
        assert_eq!((p.covered_us, p.cycle_us, p.cycles), (2000, 2000, Some(7)));
        assert_eq!(p.lead, Lead { prior_us: 8000, lead_us: 50_000, cycles: 22 });
        p.starts = Some(DrawStarts { own_us: 50_000, peer_us: 6200, peers: 3 });
        for state in [1, 2, 3, 4] {
            let source = Source { state, producer: Some(p), ..Default::default() };
            let longest = SenderWait { us: 52_000, source, ..Default::default() };
            let span = Some(SenderSpan { longest, ..Default::default() });
            let mut line = String::new();
            Detail { api: 1, state: 1, span, ..Default::default() }.append(&mut line);
            assert_eq!(line.contains("sender_draw_first_us=50000 sender_draw_peers=3 sender_peer_first_us=6200"), state == 1);
            assert_eq!(line.contains("sender_prior_us=8000 sender_lead_us=50000 sender_lead_cycles=22"), state == 1);
        }
        LAST_POINT.set(None);
        LAST_SAMPLE.set(None);
    }

    #[test]
    fn sender_producer_separates_sleep_draws_and_waits_between_generations() {
        let since = 2_000_000;
        let mut span = Activity { id: 32, first: since, ..Default::default() };
        span.sleep(since, 500_000, 5_000_000, || panic!());
        span.observe(since, 7_000_000, Some((4_000_000, 1, WAIT_OBJECT_0)), || panic!(), || Some(11));
        span.sleep(since, 6_000_000, 8_000_000, || panic!());
        DRAWS.set((24, 18, u64::MAX));
        assert_eq!(span.finish(32, 9_000_000, || Some(25)).unwrap().draws, 0);
        DRAWS.set((32, 19, u64::MAX));
        let p = span.finish(32, 9_000_000, || Some(25)).unwrap();
        assert_eq!((p.covered_us, p.waited_us, p.sleep_us), (7000, 2000, 4000));
        assert_eq!((p.calls, p.sleeps, p.draws, p.resets), (1, 2, 19, 0));
        assert_eq!((p.cycle_us, p.cycles), (2000, Some(14)));
        DRAWS.set((0, 0, 0));
    }

    #[test]
    fn sender_producer_context_is_local_bounded_and_never_measured_activity() {
        LAST_POINT.set(None);
        assert_eq!(context(0, 1_000_000, Some(14)), None);
        assert!(std::thread::spawn(|| context(1_000_000, 2_000_000, Some(30))).join().unwrap().is_none());
        let ctx = context(2_000_000, 6_000_000, Some(40));
        assert_eq!(ctx, Some((5000, 26)));
        assert_eq!(context(5_000_000, 7_000_000, Some(50)), None);
        assert_eq!(context(7_000_000, 8_000_000, Some(20)), None);
        assert_eq!(context(9_000_000, 1_008_000_001, Some(80)), None);
        assert_eq!(context(1_008_000_002, 1_008_000_003, None), None);
        for state in [1, 2, 3, 4] {
            let source = Source { state, context: ctx, ..Default::default() };
            let longest = SenderWait { us: 4100, source, ..Default::default() };
            let span = Some(SenderSpan { longest, ..Default::default() });
            let mut line = String::new();
            Detail { api: 1, state: 1, span, ..Default::default() }.append(&mut line);
            assert_eq!(line.contains("sender_context_us=5000 sender_context_cycles=26"), state == 1);
            assert!(!line.contains("sender_producer_us="));
        }
    }

    #[test]
    fn sender_producer_clips_wait_to_generation_and_reports_cycle_coverage() {
        let since = 5_000_000;
        let mut span = Activity { id: 8, first: since, ..Default::default() };
        span.observe(since, 11_000_000, Some((2_000_000, 2, WAIT_TIMEOUT)), || [17, 18], || Some(123));
        span.observe(since, 12_000_000, None, || panic!(), || panic!());
        span.observe(since, 14_000_000, Some((13_000_000, 3, WAIT_OBJECT_0)), || panic!(), || panic!());
        assert!(span.finish(16, 16_000_000, || panic!()).is_none());
        assert!(span.finish(8, 9_000_000, || panic!()).is_none());
        let p = span.finish(8, 16_000_000, || Some(456)).unwrap();
        assert_eq!((p.covered_us, p.waited_us, p.calls, p.resets), (11000, 7000, 2, 1));
        assert_eq!((p.longest_us, p.api, p.result, p.sites), (6000, 2, WAIT_TIMEOUT, [17, 18]));
        assert_eq!((p.cycle_us, p.cycles), (5000, Some(333)));
        assert!(span.finish(8, 16_000_000, || Some(1)).unwrap().cycles.is_none());
        let mut source = Source { producer: Some(p), state: 1, ..Default::default() };
        for state in [1, 2, 3, 4] {
            source.state = state;
            let longest = SenderWait { us: 15000, source, ..Default::default() };
            let span = Some(SenderSpan { longest, ..Default::default() });
            let mut line = String::new();
            Detail { api: 1, state: 1, span, ..Default::default() }.append(&mut line);
            assert_eq!(line.contains("sender_producer_us=11000 sender_producer_wait_us=7000"), state == 1);
            assert_eq!(line.contains("sender_producer_cycle_us=5000 sender_producer_cycles=333"), state == 1);
        }
    }

    #[test]
    fn sender_producer_no_stack_or_cycles_for_short_wait_and_no_mixed_workers() {
        let mut span = Activity { id: 32, first: 5000, ..Default::default() };
        span.observe(3000, 25000, Some((5000, 1, WAIT_OBJECT_0)), || panic!(), || panic!());
        ACTIVITY.set(Some(span));
        assert!(std::thread::spawn(|| ACTIVITY.get().is_none()).join().unwrap());
        let p = ACTIVITY.take().unwrap().finish(32, 80000, || panic!()).unwrap();
        assert_eq!((p.covered_us, p.waited_us, p.sites, p.cycles), (75, 20, [0; 2], None));
    }

    #[test]
    fn sender_longest_wait_is_bounded_by_two_signals_and_only_walks_new_peaks() {
        let point = SenderStart { at: Instant::now(), cycles: None, frame: 1 };
        PREVIOUS.set(None);
        assert!(snapshot(point).is_none());
        record_sender(SenderWait { us: SAMPLE_US - 1, ..Default::default() }, point.at, || panic!());
        let wait = SenderWait {
            us: 6100, api: 1, objects: 1,
            source: Source { state: 1, worker: 7, kind: 2, before: 6000, sites: [11, 13], producer: None, context: None },
            ..Default::default()
        };
        let began = point.at + std::time::Duration::from_millis(1);
        record_sender(wait, began, || [17, 19]);
        record_sender(SenderWait { us: 6000, ..Default::default() }, began, || panic!());
        let span = snapshot(SenderStart { at: point.at + std::time::Duration::from_millis(9), ..point });
        let mut record = String::new();
        Detail { api: 1, state: 1, span, ..Default::default() }.append(&mut record);
        assert!(record.contains("sender_longest_us=6100 sender_objects=1 sender_api=1 sender_result=0"));
        assert!(record.contains("sender_caller=17 sender_parent=19 sender_wake=2 sender_wake_state=1"));
        assert!(record.contains("sender_waker=7 sender_source=11 sender_source_parent=13 sender_before_us=6000"));
        assert!(record.contains("sender_wait_start_us=1000"));
        assert_eq!(LONGEST.get().us, 0);
        assert!(!following());
        PREVIOUS.set(None);
    }

    #[test]
    fn sender_watch_rejects_stale_returns_duplicate_signals_and_ambiguous_handles() {
        let key = 101;
        let deadline = || FOLLOW_START.load(Acquire) + SAMPLE_US * 1000;
        let old = arm_sender(key).unwrap();
        assert!(arm_sender(102).is_none());
        assert!(follow_signal(102, 2, || panic!(), false, deadline()).is_none());
        assert_eq!(follow_signal(key, 1, || [42, 43], false, deadline()), Some(old));
        assert_eq!(finish_sender(old, WAIT_OBJECT_0, SAMPLE_US).state, 2);
        let next = arm_sender(key).unwrap();
        assert_eq!(follow_signal(key, 2, || [5, 6], false, deadline()), Some(next));
        complete_signal(old, 0);
        let observed = finish_sender(next, WAIT_OBJECT_0, SAMPLE_US);
        assert_eq!((observed.state, observed.sites), (2, [5, 6]));
        for (result, state) in [(1, 1), (0, 3)] {
            let id = arm_sender(key).unwrap();
            assert_eq!(follow_signal(key, 1, || [9, 8], false, deadline()), Some(id));
            complete_signal(id, result);
            assert_eq!(finish_sender(id, WAIT_OBJECT_0, SAMPLE_US).state, state);
        }
        for shared in [true, false] {
            let id = arm_sender(key).unwrap();
            if !shared {
                assert!(follow_signal(key, 2, || panic!(), false, deadline() - 1).is_none());
            }
            assert!(follow_signal(key, 2, || panic!(), shared, deadline()).is_none());
            assert_eq!(finish_sender(id, WAIT_OBJECT_0, SAMPLE_US).state, 4);
        }
        let id = arm_sender(key).unwrap();
        assert_eq!(follow_signal(key, 1, || [7, 8], false, deadline()), Some(id));
        assert_eq!(finish_sender(id, WAIT_TIMEOUT, SAMPLE_US).state, 0);
        assert_eq!(FOLLOW_KEY.load(Acquire), 0);
    }

    #[test]
    fn sender_intervals_do_not_mix_threads_or_invent_cycle_deltas() {
        let at = Instant::now();
        let first = SenderStart { at, cycles: Some(100), frame: 8 };
        PREVIOUS.set(None);
        RESETS.set(42);
        assert!(snapshot(first).is_none());
        RESETS.set(9);
        WAITED.set(3000);
        assert!(std::thread::spawn(move || snapshot(first).is_none()).join().unwrap());
        let second = SenderStart { at: at + std::time::Duration::from_millis(9), cycles: Some(135), frame: 10 };
        let span = snapshot(second).expect("second observation");
        assert_eq!((span.elapsed, span.cycles, span.frames, span.resets, span.waited), (9000, Some(35), 2, 9, 3000));
        let reset = snapshot(SenderStart { cycles: Some(2), ..second }).unwrap();
        assert_eq!((reset.cycles, reset.resets, reset.waited), (None, 0, 0));
        assert!(snapshot(first).is_none());
        // SAFETY: the test changes its own last-error slot only.
        unsafe {
            let prior = GetLastError();
            SetLastError(79);
            assert_eq!(sender_wait(1, 1, || panic!(), || panic!(), || {
                assert_eq!(GetLastError(), 79);
                SetLastError(83);
                WAIT_TIMEOUT
            }), WAIT_TIMEOUT);
            assert_eq!(GetLastError(), 83);
            SetLastError(prior);
        }
        PREVIOUS.set(None);
    }

    #[test]
    #[ignore = "isolated process for the single global submission watch"]
    fn wake_probe_matches_only_same_object_and_disambiguates_failed_sends() {
        use windows_sys::Win32::System::Threading::{CreateSemaphoreW, ReleaseSemaphore, WaitForSingleObject};
        use windows_sys::Win32::Foundation::{HANDLE, CloseHandle};
        // SAFETY: create one private semaphore, keep it live until the worker
        // has joined and close it once after verifying the single acquisition.
        let sem = unsafe { CreateSemaphoreW(std::ptr::null(), 0, 1, std::ptr::null()) };
        assert!(!sem.is_null());
        let key = sem as usize;
        let now = Instant::now();
        assert!(arm(key, now));
        assert!(!arm(key, now));
        assert_eq!(signal(key+1, 1, || panic!(), || 7), 7);
        let worker = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(7));
            // SAFETY: this semaphore lives through the join.
            signal(key, 2, || [77, 88], || unsafe {
                ReleaseSemaphore(key as HANDLE, 1, std::ptr::null_mut())
            })
        });
        // SAFETY: one real bounded wait on the live semaphore.
        let result = unsafe { WaitForSingleObject(sem, 2500) };
        let d = finish(result, now.elapsed().as_micros() as u64);
        assert_ne!(worker.join().unwrap(), 0);
        assert_eq!(result, WAIT_OBJECT_0);
        assert_eq!((d.wake, d.sender), (2, [77,88]));
        assert!(matches!(d.state, 1 | 2) && d.before >= 4000 && d.worker != 0);
        // SAFETY: semaphore still live until this close.
        unsafe {
            assert_eq!(WaitForSingleObject(sem, 0), WAIT_TIMEOUT);
            assert_ne!(CloseHandle(sem), 0);
        }
        for (count, result, state) in [(0,0,0),(1,0,3),(2,0,4),(1,WAIT_TIMEOUT,0)] {
            assert!(arm(23, Instant::now()));
            for _ in 0..count {
                // SAFETY: only the test thread's error slot changes.
                unsafe {
                    SetLastError(123);
                    assert_eq!(signal(23, 2, || [0;2], || {
                        assert_eq!(GetLastError(),123);
                        SetLastError(321);
                        0
                    }),0);
                    assert_eq!(GetLastError(),321);
                }
            }
            assert_eq!(finish(result, u64::MAX).state, state);
            assert_eq!(ACTIVE.load(Acquire), 0);
        }

        // A confirmed sender now waits while the next primary wait is live.
        // Simulate both return paths synchronously to avoid a scheduling race.
        let prior = Instant::now() - std::time::Duration::from_millis(6);
        assert!(arm(41, prior));
        assert_eq!(signal(41, 2, || [1, 2], || 1), 1);
        assert_eq!(finish(WAIT_OBJECT_0, u64::MAX).state, 1);
        assert!(following());
        assert!(arm(41, Instant::now()));
        // SAFETY: this test reads and restores only its own last-error slot.
        unsafe {
            let saved = GetLastError();
            SetLastError(123);
            assert_eq!(sender_wait(1, 1, || 42, || [3, 4], || {
                assert_eq!(GetLastError(), 123);
                std::thread::sleep(std::time::Duration::from_millis(6));
                assert_eq!(signal(42, 1, || [5, 6], || 1), 1);
                SetLastError(321);
                WAIT_OBJECT_0
            }), WAIT_OBJECT_0);
            assert_eq!(GetLastError(), 321);
            SetLastError(saved);
        }
        assert_eq!(ACTIVE.load(Acquire), 41);
        assert_eq!(FOLLOW_KEY.load(Acquire), 0);
        assert_eq!(signal(41, 2, || [7, 8], || 1), 1);
        let d = finish(WAIT_OBJECT_0, u64::MAX);
        let w = d.span.unwrap().longest;
        assert_eq!((d.sender, w.caller, w.source.sites, w.source.state), ([7, 8], [3, 4], [5, 6], 1));
        assert!(w.us >= SAMPLE_US && w.source.before <= w.us);
        PREVIOUS.set(None);
        FOLLOW.set(0);
        LAST_SENDER.store(0, Release);

        // The earlier event candidate qualified this thread. Feed one
        // bounded producer wait through the actual wrapper. Its caller and
        // last error must survive until the follow observation is closed.
        assert!(ELIGIBLE.get());
        let id = arm_sender(49).unwrap();
        // SAFETY: the test accesses only this thread's Windows error slot.
        unsafe {
            let saved = GetLastError();
            SetLastError(77);
            let result = observe(1, 1, || panic!(), || [61, 62], || {
                assert_eq!(GetLastError(), 77);
                std::thread::sleep(std::time::Duration::from_millis(6));
                SetLastError(99);
                WAIT_TIMEOUT
            });
            assert_eq!(result, WAIT_TIMEOUT);
            assert_eq!(GetLastError(), 99);
            SetLastError(saved);
        }
        assert_eq!(signal(49, 1, || [71, 72], || 1), 1);
        let source = finish_sender(id, WAIT_OBJECT_0, u64::MAX);
        let producer = source.producer.unwrap();
        assert_eq!((source.state, producer.calls, producer.sites), (1, 1, [61, 62]));
        assert!(producer.waited_us >= 4000 && producer.covered_us >= producer.waited_us);
        assert!(u64::from(producer.covered_us) <= source.before);
        // A producer that neither resets a command list nor enters an
        // object wait used to vanish. Exercise the real per-generation
        // draw path, including a phase change and the counter fast path.
        let id = arm_sender(57).unwrap();
        let since = FOLLOW_START.load(Acquire);
        draw(since.saturating_sub(1));
        draw(since + 1000);
        draw(since + 3000);
        draw(since + 4_000_000);
        draw(since + 5_000_000);
        let end = since + 6_000_000;
        let token = follow_signal(57, 1, || [9, 10], false, end).unwrap();
        complete_signal(token, 1);
        let source = finish_sender(id, WAIT_OBJECT_0, 6000);
        let p = source.producer.unwrap();
        assert_eq!((p.draws, p.calls, p.resets, p.covered_us), (4, 0, 0, 5999));
        if (1..=32).contains(&source.worker) {
            assert_eq!(p.starts.unwrap().own_us, 1);
        }
        assert!(source.context.is_none());
        let next = arm_sender(58).unwrap();
        let end = FOLLOW_START.load(Acquire) + 6_000_000;
        let token = follow_signal(58, 1, || [9, 10], false, end).unwrap();
        complete_signal(token, 1);
        assert!(finish_sender(next, WAIT_OBJECT_0, 6000).producer.is_none());
        ACTIVITY.set(None);
        DRAWS.set((0, 0, 0));
        LAST_POINT.set(None);
        ELIGIBLE.set(false);
    }
}
