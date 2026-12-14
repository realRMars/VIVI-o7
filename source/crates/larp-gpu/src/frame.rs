//! Frame pacing: the title sets a frame interval and waits for each frame
//! to begin. Ours is a clock started by the first interval set, ticking
//! once per interval; the token is the frame number. Each event kind
//! (origin, vblank, flip) happens once per tick, so two waits for the same
//! kind never end on the same tick: the title polls the origin
//! with "token on time-out" (starting its next frame at once) and is paced
//! by a blocking wait for the flip before each present.
//!
//! shortcut: event offsets are ignored (every event is at the tick); tie
//! the clock to presentation if a title paces by them.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::object::{HRESULT, S_FALSE, S_OK, This};

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// Make the frame's token even if the wait times out (the title starts the
/// frame early).
const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);

// Script-only benchmark clock. Stop menu input at world entry, then wait
// for two consecutive populated windows with a drained compilation queue.
static WORLD_WINDOWS: AtomicU32 = AtomicU32::new(0);

pub(crate) fn note_world_window(populated: bool, drained: bool) {
    let old = WORLD_WINDOWS.load(Ordering::Relaxed);
    if old < 3 {
        WORLD_WINDOWS.store(next_world_phase(old, populated, drained), Ordering::Release);
    }
}

fn next_world_phase(old: u32, populated: bool, drained: bool) -> u32 {
    if old >= 3 { 3 }
    else if populated && drained { (old + 1).max(2) }
    else if populated || old > 0 { 1 }
    else { 0 }
}

#[test]
fn scripted_gameplay_waits_for_stable_populated_frames() {
    let mut phase = 0;
    for (populated, drained, expected) in [
        (false, true, 0), (true, false, 1), (true, true, 2), (false, true, 1),
        (true, true, 2), (true, false, 1), (true, true, 2), (true, true, 3), (false, false, 3),
    ] {
        phase = next_world_phase(phase, populated, drained);
        assert_eq!(phase, expected);
    }
}

pub fn scripted_world_phase() -> u32 {
    WORLD_WINDOWS.load(Ordering::Acquire)
}

struct Clock {
    start: Instant,
    interval: Duration,
    /// The tick number at `start` (ticks go on across interval changes).
    first: u64,
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);
static FRAME: AtomicU64 = AtomicU64::new(0);

fn clock() -> std::sync::MutexGuard<'static, Option<Clock>> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title's frame-rate cap as its settings last had it, in frames a
/// second (0: none seen, or no cap), and the interval the title last asked
/// for. Both are read and written only with the clock locked, so that a
/// change of one is never overwritten by what was computed before it.
static CAP: AtomicU32 = AtomicU32::new(0);
// Kept independently of CAP: zero in the title means follow its clock.
// As with CAP, the clock lock serialises reads and mode changes.
static UNPACED: AtomicBool = AtomicBool::new(false);
static ASKED_NS: AtomicU64 = AtomicU64::new(SIXTIETH.as_nanos() as u64);

/// The interval to pace by: the cap's where there is one, else `asked`.
/// After a change of the cap in a run, the title goes on asking for the
/// interval it had (#3556).
fn paced(asked: Duration, cap: u32) -> Duration {
    match cap {
        0 => asked,
        fps => Duration::from_nanos(1_000_000_000 / u64::from(fps)),
    }
}

/// [`paced`] with what is kept; the caller holds the clock's lock.
fn current_interval() -> Duration {
    let asked = Duration::from_nanos(ASKED_NS.load(Ordering::Relaxed));
    paced(asked, CAP.load(Ordering::Relaxed))
}

/// The title's settings are about to be applied with this cap.
pub fn set_cap(fps: u32) {
    set_pacing(fps, false);
}

/// Keep a real interval for polls and for the return to timed pacing.
/// The named uncapped option releases blocking frame events immediately.
pub fn set_pacing(fps: u32, unpaced: bool) {
    let mut clock = clock();
    let old_mode = UNPACED.swap(unpaced, Ordering::Relaxed);
    if CAP.swap(fps, Ordering::Relaxed) == fps && old_mode == unpaced {
        return;
    }
    if let Some(c) = clock.as_mut() {
        let interval = current_interval();
        tracing::info!(?interval, unpaced, "frame interval: the title's new cap");
        restart(c, interval);
    }
}

/// A new interval starts from now, after the last tick handed out.
fn restart(c: &mut Clock, interval: Duration) {
    c.first = LAST.iter().map(|t| t.load(Ordering::Relaxed)).max().unwrap_or(0);
    c.start = Instant::now();
    c.interval = interval;
}

/// Device method: a frame every `length` microseconds. The period is how
/// many intervals a frame may take to reach the display (pipeline depth),
/// not part of the rate.
pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    let interval = match length {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    };
    tracing::info!(?interval, "frame interval: asked by the title");
    let mut clock = clock();
    ASKED_NS.store(interval.as_nanos() as u64, Ordering::Relaxed);
    let interval = current_interval();
    let c = clock.get_or_insert_with(|| Clock {
        start: Instant::now(),
        interval,
        first: 0,
    });
    restart(c, interval);
    S_OK
}

/// Device method: events are scheduled at every tick.
pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// Frames begun so far (frame waits that ended).
pub fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Per event kind (origin, vblank, flip and later kinds): the last tick a
/// wait for it ended on.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn last(kind: u32) -> &'static AtomicU64 {
    &LAST[(kind as usize).min(LAST.len() - 1)]
}

/// The next tick after now and after the last one a wait for `kind` ended
/// on (an event happens once per tick: a wait woken a little early must not
/// let the next one end on the same tick), and how long until it.
fn next_tick(kind: u32, limit: Duration) -> (u64, Duration, Duration, bool) {
    let mut clock = clock();
    let c = clock.get_or_insert_with(|| Clock {
        start: Instant::now(),
        interval: current_interval(),
        first: 0,
    });
    let interval = c.interval;
    // Polls (including the origin's token-on-timeout path) keep their
    // original deadlines. Reserve each immediate tick under the clock
    // lock so switching back to a cap cannot reuse the last event.
    if UNPACED.load(Ordering::Relaxed) && limit >= interval {
        last(kind).fetch_max(c.first, Ordering::Relaxed);
        let tick = last(kind).fetch_add(1, Ordering::Relaxed) + 1;
        return (tick, Duration::ZERO, interval, true);
    }
    let elapsed = c.start.elapsed().as_nanos();
    let interval_ns = interval.as_nanos().max(1);
    let tick =
        (c.first + (elapsed / interval_ns + 1) as u64).max(last(kind).load(Ordering::Relaxed) + 1);
    let at = u128::from(tick - c.first) * interval_ns;
    (
        tick,
        Duration::from_nanos(at.saturating_sub(elapsed) as u64),
        interval,
        false,
    )
}

fn emits_token(kind: u32, hr: HRESULT, flags: u32) -> bool {
    kind == ORIGIN && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0)
}
/// Device method: blocks until the next tick (or the time-out); an origin
/// wait then hands out the new frame's token. Other events keep the token
/// the title passes. Ticks are absolute (start plus whole intervals), so
/// lateness never accumulates.
pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    larp_tracy::title_thread_name("title: waits for frame events");
    let _zones = crate::submitzones::enter(crate::submitzones::Place::FrameWait);
    let limit = Duration::from_millis(u64::from(timeout_ms));
    let (mut tick, mut wait, interval, immediate) = next_tick(kind, limit);
    // A poll: its time is up before the clock's next tick can come.
    let _timed = crate::framewaits::call(if limit < interval {
        crate::framewaits::Call::EventPoll
    } else {
        crate::framewaits::Call::EventWait
    });
    // A blocking wait for an event that has happened since the last wait
    // for it ended (a frame took longer than a tick) ends at once, on the
    // tick that passed: sleeping on to the next one cost 17 ms of every
    // 730 ms frame (one run: "2.0 frame waits sleeping 16.8 ms"). Polls (a
    // time-out shorter than a tick) answer as before.
    if !immediate && limit >= wait && tick > last(kind).load(Ordering::Relaxed) + 1 {
        tick -= 1;
        wait = Duration::ZERO;
    }
    crate::framewaits::slept(wait.min(limit).as_micros() as u64);
    let hr = if immediate {
        S_OK
    } else if wait > limit {
        std::thread::sleep(limit);
        TIMEOUT
    } else {
        std::thread::sleep(wait);
        last(kind).fetch_max(tick, Ordering::Relaxed);
        S_OK
    };
    #[cfg(feature = "diagnostics")]
    {
        use crate::copystat::{C, add};
        add(C::PaceWaits, 1);
        add(C::PaceUs, wait.min(limit).as_micros() as u64);
    }
    // A frame begun on a time-out takes no tick: its flip still does.
    if emits_token(kind, hr, flags) {
        // Tokens count frames (consecutive), not ticks.
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        // The title's frame as it begins one: the origin event's new token.
        larp_tracy::frame_mark_named!("title frame (origin event)");
        crate::host::tick();
        crate::stall::start();
        crate::reflex::submit_begin();
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    }
    #[cfg(feature = "diagnostics")]
    tracing::trace!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick,
        wait_us = wait.as_micros() as u64,
        frame = current(),
        "frame wait: returned"
    );
    hr
}

/// Device method: no statistics are kept, so none are returned.
pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cap_paces_in_place_of_a_stale_interval() {
        let sixtieth = SIXTIETH;
        assert_eq!(paced(sixtieth, 30), Duration::from_nanos(33_333_333));
        assert_eq!(paced(sixtieth, 40), Duration::from_millis(25));
        // No cap seen: the title's own.
        assert_eq!(paced(sixtieth, 0), sixtieth);
        for fps in [75, 90, 120, 144, 165, 240] {
            assert_eq!(paced(sixtieth, fps).as_nanos(), 1_000_000_000 / u128::from(fps));
        }
    }

    #[test]
    fn frame_rate_origin_only_emits_on_success_or_requested_timeout() {
        assert!(emits_token(ORIGIN, S_OK, 0));
        assert!(emits_token(ORIGIN, TIMEOUT, TOKEN_ON_TIMEOUT));
        assert!(!emits_token(ORIGIN, TIMEOUT, 0));
        assert!(!emits_token(2, S_OK, TOKEN_ON_TIMEOUT));
        assert!(!emits_token(1, TIMEOUT, TOKEN_ON_TIMEOUT));
    }

    #[test]
    fn the_clock_keeps_to_the_cap_and_to_the_title_without_one() {
        let interval = || clock().as_ref().map(|c| c.interval);
        // A cap seen before the clock is made by a wait.
        set_cap(40);
        next_tick(ORIGIN, Duration::ZERO);
        assert_eq!(interval(), Some(Duration::from_millis(25)));
        // The title asking for another interval does not undo it.
        set_interval(std::ptr::null_mut(), std::ptr::null_mut(), 33_333, 0, 0);
        assert_eq!(interval(), Some(Duration::from_millis(25)));
        // The cap taken away: the title's last interval again.
        set_cap(0);
        assert_eq!(interval(), Some(Duration::from_micros(33_333)));
        assert!(!next_tick(2, Duration::MAX).3);
        let before = last(2).load(Ordering::Relaxed);
        set_pacing(0, true);
        assert!(!next_tick(ORIGIN, Duration::ZERO).3);
        assert!(!next_tick(2, Duration::from_millis(1)).3);
        assert_eq!(last(2).load(Ordering::Relaxed), before);
        let (first, delay, _, immediate) = next_tick(2, Duration::MAX);
        assert!(immediate && delay.is_zero() && first > before);
        set_interval(std::ptr::null_mut(), std::ptr::null_mut(), 0, 0, 0);
        let (second, delay, interval, immediate) = next_tick(2, Duration::MAX);
        assert!(immediate && delay.is_zero() && second > first);
        assert_eq!(interval, SIXTIETH);
        set_pacing(0, false);
        let (again, _, _, immediate) = next_tick(2, Duration::MAX);
        assert!(!immediate && again > second);
        last(2).store(before, Ordering::Relaxed);
        *clock() = None;
    }
}
