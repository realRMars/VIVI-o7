//! The console's audio DSP (`chad.dll`): streams that convolve blocks of
//! float samples with an impulse response (reverb), or run other block
//! transforms, on a coprocessor.
//!
//! A title connects once with a memory block for the DSP, activates
//! streams, and submits one command per block (gains, an input and an
//! output buffer). Activation hands back a status block whose second word is
//! the ticket of the last completed command and whose fourth is its result;
//! the title checks it one block later and treats a late command as an
//! overrun. Commands complete when submitted here.
//!
//! Mono 1024-sample convolution streams are computed on the CPU using
//! partitioned frequency-domain convolution ([`convolution`]) with a 1024-point
//! real-to-complex and complex-to-real FFT ([`fft`]). Unsupported stream kinds,
//! channel counts, or block sizes output silence.
//! The opt-in dry path preserves audible convolution routes on other layouts.
//! The LARP_DSP_DRY_GAIN_DB setting adjusts that path in decibels.
//! Optional peak softening and mute affect only those dry routes, before mixing.
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering, fence};
use std::sync::{Mutex, OnceLock};

mod convolution;
mod fft;

use convolution::ConvolutionState;

use super::xasync::E_INVALIDARG;
use super::xgameruntime::{HRESULT, S_OK};
use crate::{HleModule, hle_export};

const E_POINTER: HRESULT = 0x8000_4003_u32 as i32;
const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;

const CONVOLUTION: u32 = 1;
/// Option bits that need a stereo stream, and one convolution refuses.
const DEINTERLEAVED: u32 = 2;
const STEREO_OPTIONS: u32 = DEINTERLEAVED | 8;
const NOT_FOR_CONVOLUTION: u32 = 4;

const BLOCK_SIZE: usize = 1024;

/// Whether the CPU convolution reverb is enabled. Read once so the audio
/// command path does not query the process environment for every block.
fn reverb_enabled_value(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        )
    })
}

fn reverb_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        let enabled = reverb_enabled_value(std::env::var("LARP_DSP_REVERB").ok().as_deref());
        if !enabled {
            tracing::info!("audio DSP: CPU convolution reverb disabled; passing dry input through");
        }
        enabled
    })
}

/// Dry bypass for a convolution stream, preserving the DSP command's gain ramp.
fn dry_passthrough(input: &[f32], output: &mut [f32], gains: [f32; 2]) {
    let gain_step = (gains[1] - gains[0]) / (BLOCK_SIZE as f32);
    for i in 0..BLOCK_SIZE {
        output[i] = input[i] * (gains[0] + gain_step * i as f32);
    }
}

pub struct Dsp {
    max_streams: u32,
    active: Mutex<u32>,
}

/// What activation describes.
#[repr(C, packed)]
pub struct StreamDesc {
    kind: u32,
    options: u32,
    frames: u32,
    channels: u32,
    ir_floats: u32,
    ir: *const f32,
}

/// The status block a stream's owner polls.
#[repr(C)]
pub struct Status {
    submitted: u32,
    completed: u32,
    reserved: u32,
    result: HRESULT,
}

pub struct Stream {
    dsp: *mut Dsp,
    frames: u32,
    channels: u32,
    status: Box<Status>,
    convolution: Option<ConvolutionState>,
    dry_gain: Option<&'static AtomicU32>,
    interleaved: bool,
}

/// One block of work.
#[repr(C)]
pub struct Command {
    gains: [f32; 2],
    input: *const f32,
    output: *mut f32,
    reserved: u64,
}

pub extern "system" fn XDspConnectWithMaximumStreamLimit(
    base: *mut c_void,
    base_length: u32,
    ir_seconds: u32,
    max_streams: u32,
    max_channels: u32,
    out: *mut *mut Dsp,
) -> HRESULT {
    if base.is_null()
        || !(0x1_0000..=0x1F40_0000).contains(&base_length)
        || ir_seconds > 0x80
        || max_streams > 0x100
        || max_channels > 2
    {
        return E_INVALIDARG;
    }
    if out.is_null() {
        return E_POINTER;
    }
    tracing::debug!(
        base_length,
        ir_seconds,
        max_streams,
        max_channels,
        "audio DSP: connected"
    );
    let dsp = Box::new(Dsp {
        max_streams,
        active: Mutex::new(0),
    });
    // SAFETY: checked non-null.
    unsafe { out.write(Box::into_raw(dsp)) };
    S_OK
}

pub extern "system" fn XDspDisconnect(dsp: *mut Dsp) -> HRESULT {
    if dsp.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: made by `XDspConnectWithMaximumStreamLimit`; disconnected
    // once, after its streams.
    drop(unsafe { Box::from_raw(dsp) });
    S_OK
}

fn valid(desc: &StreamDesc) -> bool {
    let (kind, options, frames, channels) = (desc.kind, desc.options, desc.frames, desc.channels);
    let shape = if kind == CONVOLUTION {
        (1..=2).contains(&channels)
            && matches!(frames, 0x200 | 0x400)
            && options & NOT_FOR_CONVOLUTION == 0
    } else {
        channels == 1 && matches!(frames, 0x200 | 0x400 | 0x800)
    };
    shape && (options & STEREO_OPTIONS == 0 || channels == 2)
}

pub extern "system" fn XDspActivate(
    dsp: *mut Dsp,
    desc: *const StreamDesc,
    status: *mut *const Status,
    stream: *mut *mut Stream,
) -> HRESULT {
    if status.is_null() || stream.is_null() {
        return E_POINTER;
    }
    if dsp.is_null() || desc.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null; the title passes its description.
    let desc = unsafe { &*desc };
    if !valid(desc) {
        return E_INVALIDARG;
    }
    let (kind, options, frames, channels) = (desc.kind, desc.options, desc.frames, desc.channels);
    tracing::trace!(
        kind,
        options,
        frames,
        channels,
        "audio DSP stream: activated"
    );
    {
        // SAFETY: a connection from `XDspConnectWithMaximumStreamLimit`.
        let dsp = unsafe { &*dsp };
        let mut active = dsp.active.lock().unwrap_or_else(|e| e.into_inner());
        if *active >= dsp.max_streams {
            return E_OUTOFMEMORY;
        }
        *active += 1;
    }
    let dry = kind == CONVOLUTION && dry_convolution();
    let new = Box::new(Stream {
        dsp,
        frames: desc.frames,
        channels: desc.channels,
        status: Box::new(Status {
            submitted: 0,
            completed: 0,
            reserved: 0,
            result: S_OK,
        }),
        convolution: if dry { None } else { ConvolutionState::from_desc(desc) },
        dry_gain: dry.then(dry_gain),
        interleaved: channels == 2 && options & DEINTERLEAVED == 0,
    });
    // SAFETY: checked non-null.
    unsafe {
        status.write(&*new.status);
        stream.write(Box::into_raw(new));
    }
    S_OK
}

pub extern "system" fn XDspDeactivate(stream: *mut Stream) -> HRESULT {
    if stream.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: made by `XDspActivate`; deactivated once.
    let stream = unsafe { Box::from_raw(stream) };
    // SAFETY: the connection outlives its streams.
    let dsp = unsafe { &*stream.dsp };
    *dsp.active.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
    S_OK
}

fn dry_convolution() -> bool {
    static DRY: OnceLock<bool> = OnceLock::new();
    *DRY.get_or_init(|| std::env::var_os("LARP_DSP_DRY_CONVOLUTION").is_some_and(|v| v == "1"))
}

// Resolve the environment once at activation or the first menu change.
// Every live dry stream shares the same scalar. No other data is
// published with it, so each block needs only a relaxed load.
fn dry_gain() -> &'static AtomicU32 {
    static GAIN: OnceLock<AtomicU32> = OnceLock::new();
    GAIN.get_or_init(|| {
        let gain = decode_dry_gain(std::env::var("LARP_DSP_DRY_GAIN_DB").ok().as_deref());
        AtomicU32::new(gain.to_bits())
    })
}

pub(crate) fn set_dry_gain_db(value: &str) {
    dry_gain().store(decode_dry_gain(Some(value)).to_bits(), Ordering::Relaxed);
}

// One snapshot per block. Mute leaves the user's gain and peak choice intact.
const DRY_PEAKS: u32 = 1;
const DRY_MUTE: u32 = 2;
static DRY_FLAGS: AtomicU32 = AtomicU32::new(0);

fn set_dry_flag(flags: &AtomicU32, bit: u32, enabled: bool) {
    if enabled {
        flags.fetch_or(bit, Ordering::Relaxed);
    } else {
        flags.fetch_and(!bit, Ordering::Relaxed);
    }
}

pub(crate) fn set_dry_peaks(enabled: bool) {
    set_dry_flag(&DRY_FLAGS, DRY_PEAKS, enabled);
}

pub(crate) fn set_dry_mute(enabled: bool) {
    set_dry_flag(&DRY_FLAGS, DRY_MUTE, enabled);
}

/// Unity slope up to the knee. The remaining headroom then decreases
/// smoothly towards zero, with the same slope at the join on both sides.
fn soft_dry_peak(sample: f32) -> f32 {
    const KNEE: f32 = 0.875;
    const ROOM: f32 = 1.0 - KNEE;
    if !sample.is_finite() {
        return 0.0;
    }
    let level = sample.abs();
    if level <= KNEE {
        return sample;
    }
    (1.0 - ROOM * ROOM / (level - KNEE + ROOM)).copysign(sample)
}

fn decode_dry_gain(value: Option<&str>) -> f32 {
    10.0_f32.powf(dry_gain_db(value) / 20.0)
}

pub(crate) fn dry_gain_db(value: Option<&str>) -> f32 {
    value
        .and_then(|value| value.trim().parse::<f32>().ok())
        .filter(|db| db.is_finite())
        .unwrap_or(0.0)
        .clamp(-12.0, 12.0)
}

/// # Safety
/// Both pointers cover one block of floats. The buffers may overlap or be
/// unaligned, and the output must be writable.
unsafe fn copy_dry(command: &Command, frames: usize, channels: usize, interleaved: bool, gain: f32, flags: u32) {
    let samples = frames * channels;
    if flags & DRY_MUTE != 0 {
        // SAFETY: the entire output block is writable, including unaligned blocks.
        unsafe { std::ptr::write_bytes(command.output.cast::<u8>(), 0, samples * size_of::<f32>()) };
        return;
    }
    // SAFETY: both buffers cover the complete block, and copy permits overlap.
    unsafe {
        std::ptr::copy(
            command.input.cast::<u8>(),
            command.output.cast::<u8>(),
            samples * size_of::<f32>(),
        );
    }
    // Select once. Without protection, the unity path remains a single copy
    // and the ordinary ramp does no per-sample peak work.
    // SAFETY: the preceding copy initialized every output sample.
    unsafe {
        if flags & DRY_PEAKS != 0 {
            dry_ramp::<true>(command, frames, channels, interleaved, gain);
        } else if gain != 1.0 || command.gains != [1.0, 1.0] {
            dry_ramp::<false>(command, frames, channels, interleaved, gain);
        }
    }
}

/// # Safety
/// The output contains one initialized, writable block of possibly unaligned floats.
unsafe fn dry_ramp<const PEAKS: bool>(command: &Command, frames: usize, channels: usize, interleaved: bool, gain: f32) {
    let [begin, end] = command.gains.map(|value| value * gain);
    let step = (end - begin) / frames as f32;
    for sample in 0..frames * channels {
        let frame = if interleaved { sample / channels } else { sample % frames };
        // SAFETY: each sample is within the output block and may be unaligned.
        unsafe {
            let at = command.output.add(sample);
            let value = at.read_unaligned() * (begin + step * frame as f32);
            at.write_unaligned(if PEAKS { soft_dry_peak(value) } else { value });
        }
    }
}

/// Processes one block and publishes completion: mono 1024-sample convolution
/// runs on the CPU; unsupported modes write silence.
pub extern "system" fn XDspSubmitCommand(
    stream: *mut Stream,
    command: *const Command,
    ticket: *mut u32,
) -> HRESULT {
    if stream.is_null() || command.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: a stream from `XDspActivate`, the title's command.
    let (stream, command) = unsafe { (&mut *stream, &*command) };
    if !command.output.is_null() {
        if let Some(gain) = stream.dry_gain && !command.input.is_null() {
            // SAFETY: the activated stream describes the two supplied buffers.
            unsafe {
                copy_dry(
                    command,
                    stream.frames as usize,
                    stream.channels as usize,
                    stream.interleaved,
                    f32::from_bits(gain.load(Ordering::Relaxed)),
                    DRY_FLAGS.load(Ordering::Relaxed),
                )
            };
        } else if let Some(conv) = stream.convolution.as_mut()
            && !command.input.is_null()
        {
            // SAFETY: mono 1024-sample convolution stream; title provides one
            // `BLOCK_SIZE` input block and one `BLOCK_SIZE` output block.
            let (input, output) = unsafe {
                (
                    std::slice::from_raw_parts(command.input, BLOCK_SIZE),
                    std::slice::from_raw_parts_mut(command.output, BLOCK_SIZE),
                )
            };
            if reverb_enabled() {
                conv.process(input, output, command.gains);
            } else {
                dry_passthrough(input, output, command.gains);
            }
        } else {
            let samples = (stream.frames * stream.channels) as usize;
            // SAFETY: the title's output buffer holds one block of the stream.
            unsafe { std::ptr::write_bytes(command.output, 0, samples) };
        }
    }
    let status = &mut *stream.status;
    let next = status.submitted.wrapping_add(1);
    // SAFETY: the status block is read by title code on other threads; the
    // release fence ensures output samples are visible before `completed`.
    unsafe {
        std::ptr::write_volatile(&mut status.submitted, next);
        std::ptr::write_volatile(&mut status.result, S_OK);
        fence(Ordering::Release);
        std::ptr::write_volatile(&mut status.completed, next);
    }
    if !ticket.is_null() {
        // SAFETY: optional out parameter.
        unsafe { ticket.write(next) };
    }
    S_OK
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "dsp",
        dlls: &["chad.dll"],
        exports: vec![
            hle_export!(XDspConnectWithMaximumStreamLimit),
            hle_export!(XDspDisconnect),
            hle_export!(XDspActivate),
            hle_export!(XDspDeactivate),
            hle_export!(XDspSubmitCommand),
        ],
    }
}

#[cfg(test)]
pub(super) fn test_desc(kind: u32, frames: u32, channels: u32, ir: &[f32]) -> StreamDesc {
    StreamDesc {
        kind,
        options: 0,
        frames,
        channels,
        ir_floats: ir.len() as u32,
        ir: if ir.is_empty() {
            std::ptr::null()
        } else {
            ir.as_ptr()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::fft::{FFT_SIZE, IFFT_SCALE};
    use super::*;

    #[test]
    fn reverb_switch_defaults_on_and_accepts_off_values() {
        assert!(reverb_enabled_value(None));
        assert!(reverb_enabled_value(Some("1")));
        assert!(reverb_enabled_value(Some("true")));
        assert!(!reverb_enabled_value(Some("0")));
        assert!(!reverb_enabled_value(Some("off")));
        assert!(!reverb_enabled_value(Some(" false ")));
    }

    #[test]
    fn dry_bypass_preserves_input_and_gain_ramp() {
        let input = vec![1.0f32; BLOCK_SIZE];
        let mut output = vec![0.0f32; BLOCK_SIZE];
        dry_passthrough(&input, &mut output, [0.25, 0.75]);
        assert!((output[0] - 0.25).abs() < 1e-6);
        assert!((output[BLOCK_SIZE - 1] - (0.25 + 0.5 * 1023.0 / 1024.0)).abs() < 1e-6);
    }

    #[test]
    fn dry_path_preserves_both_channel_layouts() {
        for (interleaved, samples, expected) in [
            (true, [2.0, 4.0, 6.0, 8.0], [0.0, 0.0, 3.0, 4.0]),
            (false, [2.0, 6.0, 4.0, 8.0], [0.0, 3.0, 0.0, 4.0]),
        ] {
            let mut output = [0.0; 4];
            let command = Command { gains: [0.0, 1.0], input: samples.as_ptr(), output: output.as_mut_ptr(), reserved: 0 };
            // SAFETY: both arrays hold two stereo frames.
            unsafe { copy_dry(&command, 2, 2, interleaved, 1.0, 0) };
            assert_eq!(output, expected);
        }
    }

    #[test]
    fn dry_path_copies_overlapping_buffers_at_unity() {
        let mut block = [1.0, 2.0, 3.0, 4.0, 0.0];
        let command = Command {
            gains: [1.0, 1.0],
            input: block.as_ptr(),
            output: block.as_mut_ptr().wrapping_add(1),
            reserved: 0,
        };
        // SAFETY: both four-sample ranges fit in the block.
        unsafe { copy_dry(&command, 4, 1, false, 1.0, 0) };
        assert_eq!(block, [1.0, 1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn dry_gain_changes_on_an_active_stream_at_the_next_block() {
        static GAIN: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
        let mut stream = Stream {
            dsp: std::ptr::null_mut(),
            frames: 2,
            channels: 1,
            status: Box::new(Status { submitted: 0, completed: 0, reserved: 0, result: S_OK }),
            convolution: None,
            dry_gain: Some(&GAIN),
            interleaved: false,
        };
        let input = [0.25, -0.5];
        let mut output = [0.0; 2];
        let command = Command { gains: [0.5, 1.0], input: input.as_ptr(), output: output.as_mut_ptr(), reserved: 0 };
        for db in ["0", "5", "-6", "0"] {
            let gain = decode_dry_gain(Some(db));
            GAIN.store(gain.to_bits(), Ordering::Relaxed);
            assert_eq!(XDspSubmitCommand(&raw mut stream, &command, std::ptr::null_mut()), S_OK);
            assert!((output[0] - 0.125 * gain).abs() < 1e-6);
            assert!((output[1] + 0.375 * gain).abs() < 1e-6);
        }
        assert_eq!(stream.status.completed, 4);
    }

    #[test]
    fn dry_gain_adjusts_the_title_ramp_and_bounds_the_setting() {
        let gain = decode_dry_gain(Some(" 3 "));
        assert!((gain - 1.41254).abs() < 0.00001);
        assert_eq!(decode_dry_gain(None), 1.0);
        assert_eq!(decode_dry_gain(Some("NaN")), 1.0);
        assert_eq!(decode_dry_gain(Some("99")), decode_dry_gain(Some("12")));
        let input = [0.5, -0.5];
        let mut output = [0.0; 2];
        let command = Command { gains: [0.0, 1.0], input: input.as_ptr(), output: output.as_mut_ptr(), reserved: 0 };
        // SAFETY: the arrays hold two mono frames.
        unsafe { copy_dry(&command, 2, 1, false, gain, 0) };
        assert_eq!(output, [0.0, -gain * 0.25]);
    }

    #[test]
    fn dry_peaks_pass_quiet_samples_and_soften_both_polarities() {
        for x in [-0.875_f32, -0.0, 0.0, 0.5, 0.875] {
            assert_eq!(soft_dry_peak(x).to_bits(), x.to_bits());
        }
        let mut last = 0.875;
        for x in [0.876, 1.0, 2.0, 10.0, f32::MAX] {
            let y = soft_dry_peak(x);
            assert!(y >= last && y <= 1.0 && y < x);
            assert_eq!(soft_dry_peak(-x), -y);
            last = y;
        }
        for x in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(soft_dry_peak(x), 0.0);
        }
    }

    #[test]
    fn dry_peaks_follow_the_command_ramp_and_gain_in_both_stereo_layouts() {
        let limited = soft_dry_peak(1.5);
        for (interleaved, expected) in [
            (true, [0.75, -0.75, limited, -limited]),
            (false, [0.75, -limited, 0.75, -limited]),
        ] {
            let input = [0.75, -0.75, 0.75, -0.75];
            let mut output = [0.0; 4];
            let command = Command { gains: [0.5, 1.5], input: input.as_ptr(), output: output.as_mut_ptr(), reserved: 0 };
            // SAFETY: both arrays hold two stereo frames.
            unsafe { copy_dry(&command, 2, 2, interleaved, 2.0, DRY_PEAKS) };
            assert_eq!(output, expected);
        }
    }

    #[test]
    fn dry_mute_preserves_peak_choice_and_neutral_reproduces_the_original_block() {
        let flags = AtomicU32::new(0);
        let input = [2.0, -0.25];
        let mut output = [0.0; 2];
        let command = Command { gains: [1.0, 1.0], input: input.as_ptr(), output: output.as_mut_ptr(), reserved: 0 };
        for (bit, on, expected) in [
            (DRY_PEAKS, true, [soft_dry_peak(2.0), -0.25]),
            (DRY_MUTE, true, [0.0, 0.0]),
            (DRY_MUTE, false, [soft_dry_peak(2.0), -0.25]),
            (DRY_PEAKS, false, input),
        ] {
            set_dry_flag(&flags, bit, on);
            // SAFETY: both arrays hold two mono samples.
            unsafe { copy_dry(&command, 2, 1, false, 1.0, flags.load(Ordering::Relaxed)) };
            assert_eq!(output, expected);
        }
    }

    #[test]
    fn unsupported_modes_output_silence_and_publish_completion() {
        let mut dsp_mem = vec![0u8; 0x1_0000];
        let mut dsp = std::ptr::null_mut();
        let hr = XDspConnectWithMaximumStreamLimit(
            dsp_mem.as_mut_ptr().cast(),
            dsp_mem.len() as u32,
            1,
            4,
            2,
            &mut dsp,
        );
        assert_eq!(hr, S_OK);
        assert!(!dsp.is_null());

        let dummy_ir = vec![1.0f32; FFT_SIZE];
        for (kind, frames, channels, ir) in [
            (CONVOLUTION, BLOCK_SIZE as u32, 2, &[][..]),
            (CONVOLUTION, 0x200, 1, dummy_ir.as_slice()),
            (2, BLOCK_SIZE as u32, 1, &[][..]),
        ] {
            let desc = test_desc(kind, frames, channels, ir);
            let mut status_ptr = std::ptr::null();
            let mut stream = std::ptr::null_mut();
            assert_eq!(XDspActivate(dsp, &desc, &mut status_ptr, &mut stream), S_OK);
            assert!(!status_ptr.is_null());
            assert!(!stream.is_null());

            let samples = (frames * channels) as usize;
            let input = vec![1.0f32; samples];
            let mut output = vec![1.0f32; samples + 16];
            let cmd = Command {
                gains: [1.0, 1.0],
                input: input.as_ptr(),
                output: output.as_mut_ptr(),
                reserved: 0,
            };
            let mut ticket = 0u32;
            assert_eq!(XDspSubmitCommand(stream, &cmd, &mut ticket), S_OK);
            assert_eq!(ticket, 1);
            assert!(output[..samples].iter().all(|&s| s == 0.0));
            assert!(output[samples..].iter().all(|&s| s == 1.0));

            // SAFETY: `status_ptr` points to the stream's live status block until deactivation.
            let status = unsafe { &*status_ptr };
            assert_eq!(status.submitted, 1);
            assert_eq!(status.completed, 1);
            assert_eq!(status.result, S_OK);

            assert_eq!(XDspDeactivate(stream), S_OK);
        }

        assert_eq!(XDspDisconnect(dsp), S_OK);
    }

    #[test]
    fn active_mono_convolution_runs_through_submit_command() {
        let mut dsp_mem = vec![0u8; 0x1_0000];
        let mut dsp = std::ptr::null_mut();
        assert_eq!(
            XDspConnectWithMaximumStreamLimit(
                dsp_mem.as_mut_ptr().cast(),
                dsp_mem.len() as u32,
                1,
                4,
                2,
                &mut dsp,
            ),
            S_OK
        );

        let mut ir = vec![0.0f32; FFT_SIZE];
        ir[2 * 4] = 1.0;
        let desc = test_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);
        let mut status_ptr = std::ptr::null();
        let mut stream = std::ptr::null_mut();
        assert_eq!(XDspActivate(dsp, &desc, &mut status_ptr, &mut stream), S_OK);

        let mut input = vec![0.0f32; BLOCK_SIZE];
        input[0] = 1.0;
        let mut output = vec![0.0f32; BLOCK_SIZE];
        let cmd = Command {
            gains: [0.25, 0.75],
            input: input.as_ptr(),
            output: output.as_mut_ptr(),
            reserved: 0,
        };
        let mut ticket = 0u32;
        assert_eq!(XDspSubmitCommand(stream, &cmd, &mut ticket), S_OK);
        assert_eq!(ticket, 1);

        // SAFETY: `status_ptr` points to the stream's live status block until deactivation.
        let status = unsafe { &*status_ptr };
        assert_eq!(
            (status.submitted, status.completed, status.result),
            (1, 1, S_OK)
        );

        for (i, &sample) in output.iter().enumerate() {
            let n = (BLOCK_SIZE + i) as f32;
            let gain = 0.25 + 0.5 * (i as f32 / BLOCK_SIZE as f32);
            let expected = 2.0
                * (2.0 * std::f32::consts::PI * 4.0 * n / FFT_SIZE as f32).cos()
                * IFFT_SCALE
                * gain;
            assert!(
                (sample - expected).abs() < 1e-5,
                "sample {i}: {sample} vs {expected}"
            );
        }

        assert_eq!(XDspDeactivate(stream), S_OK);
        assert_eq!(XDspDisconnect(dsp), S_OK);
    }
}

/// Sizes and offsets matching GDK `xdspaudio.h`.
#[cfg(test)]
mod abi {
    use super::*;

    #[test]
    fn layouts_match_the_console() {
        assert_layout!(StreamDesc, 28, {
            kind: 0,
            options: 4,
            frames: 8,
            channels: 12,
            ir_floats: 16,
            ir: 20,
        });
        assert_layout!(Status, 16, {
            submitted: 0,
            completed: 4,
            reserved: 8,
            result: 12,
        });
        assert_layout!(Command, 32, {
            gains: 0,
            input: 8,
            output: 16,
            reserved: 24,
        });
    }
}
