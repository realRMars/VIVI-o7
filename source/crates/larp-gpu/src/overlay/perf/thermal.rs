//! Only the detailed F9 panel requests samples. Nothing on the submission
//! path talks to the NVIDIA driver or waits on another program's mutex.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

mod cpu;
mod gpu;

#[repr(u8)]
#[derive(Debug, Copy, Clone, Ord, PartialOrd, Eq, PartialEq)]
pub(super) enum State { Unknown, Clear, External, Limit, Htc }

impl State {
    fn from_code(n: u64) -> Self {
        match n & 15 {
            1 => Self::Clear, 2 => Self::External, 3 => Self::Limit, 4 => Self::Htc,
            _ => Self::Unknown,
        }
    }
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
static REQUEST: AtomicU64 = AtomicU64::new(0);
static PAIR: AtomicU64 = AtomicU64::new(0);
fn tick() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

fn pack(ms: u64, cpu: State, gpu: State) -> u64 {
    (ms << 8) | ((gpu as u64) << 4) | cpu as u64
}
fn unpack(pair: u64, ms: u64) -> [State;2] {
    if pair == 0 || ms.saturating_sub(pair >> 8) > 1800 {
        [State::Unknown;2]
    } else {
        [State::from_code(pair),State::from_code(pair >> 4)]
    }
}
struct Retire;
impl Drop for Retire {
    fn drop(&mut self) {
        PAIR.store(0,Ordering::Release);
        ACTIVE.store(false,Ordering::Release);
    }
}
fn sample(session: u32) {
    let _retire = Retire;
    let gpu = gpu::Gpu::open();
    let mut bytes = Vec::new();
    while super::toggles() == session && tick().saturating_sub(REQUEST.load(Ordering::Acquire)) <= 2000 {
        let start = tick();
        let cpu = cpu::read(&mut bytes).unwrap_or(State::Unknown);
        let video = match gpu.as_ref().and_then(gpu::Gpu::read) {
            Some(true) => State::Limit,
            Some(false) => State::Clear,
            None => State::Unknown,
        };
        if super::toggles() != session { break; }
        PAIR.store(pack(start,cpu,video),Ordering::Release);
        std::thread::sleep(Duration::from_millis(500));
    }
}
pub(super) fn lights() -> [State;2] {
    let session = super::toggles();
    if super::Size::of(session) != super::Size::Medium { return [State::Unknown;2]; }
    let ms = tick();
    REQUEST.store(ms,Ordering::Release);
    if !ACTIVE.load(Ordering::Acquire)
        && ACTIVE.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).is_ok()
    {
        if std::thread::Builder::new().name("vivi-thermal".into()).spawn(move || sample(session)).is_err() {
            ACTIVE.store(false,Ordering::Release);
        }
    }
    unpack(PAIR.load(Ordering::Acquire),ms)
}

#[test]
fn thermal_expired_sample_never_looks_green() {
    let pair = pack(40,State::Htc,State::Clear);
    assert_eq!(unpack(pair,440),[State::Htc,State::Clear]);
    assert_eq!(unpack(pair,2000),[State::Unknown;2]);
    assert_eq!(unpack(0,0),[State::Unknown;2]);
}
