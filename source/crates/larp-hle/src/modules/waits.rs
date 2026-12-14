//! The title's `Sleep`, passed to the host with the call's place in the
//! title noted for the frame's waits (`larp_gpu::framewaits`): its
//! polls sleep where its render thread ends a frame and where one of its
//! pools has run out, and only the place tells those apart.
//!
//! The optional `LARP_WAIT_SPIN_US` setting lets all title-imported non-alertable single-object waits poll briefly
//! before blocking; it has no caller-RVA filter. It is off by default; see the FAQ before enabling it.
#![allow(non_snake_case)]

use std::hint::spin_loop;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    WaitForMultipleObjects as host_wait_for_multiple_objects,
    WaitForMultipleObjectsEx as host_wait_for_multiple_objects_ex,
    WaitForSingleObject as host_wait_for_single_object,
    WaitForSingleObjectEx as host_wait_for_single_object_ex,
};

use crate::{HleModule, hle_export, runtime};
use larp_gpu::framewaits::wake;

/// `Sleep(ms)`: the return address is the place, and it is on the stack
/// only here, before any frame of ours.
#[unsafe(naked)]
extern "system" fn Sleep(_ms: u32) {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym sleep_from)
}

/// `Sleep(ms)` called from `caller`.
extern "system" fn sleep_from(ms: u32, caller: usize) {
    // An offset past the image's end is a caller above the title, and
    // reads as one.
    let place = runtime::main_image()
        .and_then(|base| caller.checked_sub(base))
        .unwrap_or(0);
    // SAFETY: plain wait.
    larp_gpu::framewaits::title_sleep(place, ms, || unsafe {
        windows_sys::Win32::System::Threading::Sleep(ms)
    });
}

/// Maximum spin window accepted from the environment. Longer windows
/// have already shown diminishing returns and can steal time from workers.
const MAX_WAIT_SPIN_US: u32 = 200;

/// Poll cadence while the title's wait is in its short spin window.
const WAIT_POLL_INTERVAL: Duration = Duration::from_micros(1);

/// Parse the opt-in spin window, keeping malformed values and unset values off.
fn parse_wait_spin_us(raw: Option<&str>) -> u32 {
    raw.and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(0)
        .min(MAX_WAIT_SPIN_US)
}

/// The spin window is fixed at module initialization, before title imports are resolved.
fn wait_spin_us() -> u32 {
    static SPIN_US: OnceLock<u32> = OnceLock::new();
    *SPIN_US.get_or_init(|| {
        let raw = std::env::var("LARP_WAIT_SPIN_US").ok();
        let requested = raw
            .as_deref()
            .and_then(|value| value.trim().parse::<u32>().ok());
        let spin_us = parse_wait_spin_us(raw.as_deref());

        if let Some(requested) = requested {
            if requested > MAX_WAIT_SPIN_US {
                tracing::warn!(
                    requested_us = requested,
                    max_us = MAX_WAIT_SPIN_US,
                    "LARP_WAIT_SPIN_US was clamped"
                );
            }
        } else if raw.is_some() {
            tracing::warn!("invalid LARP_WAIT_SPIN_US; wait polling remains disabled");
        }

        if spin_us != 0 {
            tracing::info!(
                spin_us,
                "opt-in title wait polling enabled (non-alertable single-object waits)"
            );
        }
        spin_us
    })
}

/// Poll a waitable object briefly before making the requested blocking wait.
///
/// A zero-timeout wait is not a peek: if the object is signaled, the call
/// performs the normal acquisition/auto-reset and that result belongs to
/// the caller. Only WAIT_TIMEOUT is safe to retry. If the object is signaled
/// after the last poll, it remains signaled for the final blocking wait.
///
/// A finite timeout can be extended by the spin window plus one in-flight poll;
/// INFINITE remains infinite because internal WAIT_TIMEOUT results are never returned.
#[inline]
fn wait_with_spin(timeout_ms: u32, spin_us: u32, mut wait: impl FnMut(u32) -> u32) -> u32 {
    if timeout_ms == 0 || spin_us == 0 {
        return wait(timeout_ms);
    }

    let deadline = Instant::now() + Duration::from_micros(u64::from(spin_us));
    let mut first_poll = true;
    loop {
        if !first_poll && Instant::now() >= deadline {
            break;
        }
        first_poll = false;

        let result = wait(0);
        if result != WAIT_TIMEOUT {
            return result;
        }

        let now = Instant::now();
        if now >= deadline {
            break;
        }

        let next_poll = now + WAIT_POLL_INTERVAL;
        while {
            let now = Instant::now();
            now < next_poll && now < deadline
        } {
            spin_loop();
        }
    }

    wait(timeout_ms)
}

/// Alertable waits are passed straight through so APC delivery remains exactly
/// the host API's responsibility.
#[inline]
fn wait_ex_with_spin(
    timeout_ms: u32,
    spin_us: u32,
    alertable: i32,
    mut wait: impl FnMut(u32, i32) -> u32,
) -> u32 {
    if alertable != 0 {
        return wait(timeout_ms, alertable);
    }

    wait_with_spin(timeout_ms, spin_us, |timeout| wait(timeout, alertable))
}

fn relative_sites(base: usize, size: usize, frames: &[*mut std::ffi::c_void]) -> [u32; 2] {
    let mut offsets = frames.iter().filter_map(|&pc| {
        let offset = (pc as usize).checked_sub(base)?;
        (offset > 0 && offset < size).then_some(offset as u32)
    });
    [offsets.next().unwrap_or(0), offsets.next().unwrap_or(0)]
}

// Only a long wait or its matching signal reaches here. Keep just the first
// two return offsets inside the main image. Zero means the unwind missed it.
#[inline(never)]
fn sites() -> [u32; 2] {
    use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
    let Some(base) = runtime::main_image() else { return [0; 2] };
    let mut frames = [std::ptr::null_mut(); 18];
    // SAFETY: bounded by the writable array with no optional hash destination.
    let count = unsafe {
        RtlCaptureStackBackTrace(0, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut())
    };
    relative_sites(base, runtime::image_size(base), &frames[..count as usize])
}

fn one_key(handles: *const HANDLE) -> usize {
    use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess};
    let mut key = 0usize;
    let mut read = 0;
    // SAFETY: ask Windows to copy one word to a local variable. An invalid
    // array disables the match and the real wait still receives its input.
    let ok = unsafe {
        ReadProcessMemory(GetCurrentProcess(), handles.cast(), (&raw mut key).cast(),
            size_of::<usize>(), &mut read)
    };
    if ok != 0 && read == size_of::<usize>() { key } else { 0 }
}

extern "system" fn SetEvent(event: HANDLE) -> i32 {
    // SAFETY: pass through the caller's handle unchanged once.
    wake::signal(event as usize, 1, sites, || unsafe {
        windows_sys::Win32::System::Threading::SetEvent(event)
    })
}

extern "system" fn ReleaseSemaphore(sem: HANDLE, count: i32, previous: *mut i32) -> i32 {
    // SAFETY: forward the original handle, count and optional output exactly once.
    wake::signal(sem as usize, 2, sites, || unsafe {
        windows_sys::Win32::System::Threading::ReleaseSemaphore(sem, count, previous)
    })
}

extern "system" fn ReleaseMutex(mutex: HANDLE) -> i32 {
    // SAFETY: release on the original caller's thread.
    wake::signal(mutex as usize, 3, sites, || unsafe {
        windows_sys::Win32::System::Threading::ReleaseMutex(mutex)
    })
}

#[inline]
fn observed(objects: u32, timeout_ms: u32, alertable: i32, api: u8,
            key: impl FnOnce() -> usize, wait: impl FnOnce() -> u32) -> u32 {
    if timeout_ms == 0 || alertable != 0 { return wait(); }
    wake::observe(objects, api, key, sites, wait)
}

/// The title's WaitForSingleObject, with the optional poll-before-block path.
extern "system" fn WaitForSingleObject(handle: HANDLE, timeout_ms: u32) -> u32 {
    // SAFETY: forward the caller's handle for the duration of this call.
    observed(1, timeout_ms, 0, 1, || handle as usize, || wait_with_spin(timeout_ms, wait_spin_us(), |timeout| unsafe {
        host_wait_for_single_object(handle, timeout)
    }))
}

/// The title's WaitForSingleObjectEx; alertable waits are never polled.
extern "system" fn WaitForSingleObjectEx(handle: HANDLE, timeout_ms: u32, alertable: i32) -> u32 {
    observed(1, timeout_ms, alertable, 2, || handle as usize, || wait_ex_with_spin(
        timeout_ms,
        wait_spin_us(),
        alertable,
        // SAFETY: same handle, preserving alertable semantics.
        |timeout, alertable| unsafe { host_wait_for_single_object_ex(handle, timeout, alertable) },
    ))
}

extern "system" fn WaitForMultipleObjects(n: u32, handles: *const HANDLE, all: i32, ms: u32) -> u32 {
    // SAFETY: pass the original array and length through synchronously exactly once.
    observed(n, ms, 0, 3, || one_key(handles), || unsafe { host_wait_for_multiple_objects(n, handles, all, ms) })
}

extern "system" fn WaitForMultipleObjectsEx(n: u32, handles: *const HANDLE, all: i32, ms: u32, alert: i32) -> u32 {
    // SAFETY: no poll or replay of multi-object acquisitions or APCs.
    observed(n, ms, alert, 4, || one_key(handles), || unsafe { host_wait_for_multiple_objects_ex(n, handles, all, ms, alert) })
}

pub(crate) fn module() -> HleModule {
    let mut exports = vec![hle_export!(Sleep)];
    // Keep ordinary launches on the host path. Timing never enables polling.
    let timing = larp_core::switch::on("LARP_CARD_TIMES");
    if wait_spin_us() != 0 || timing {
        exports.push(hle_export!(WaitForSingleObject));
        exports.push(hle_export!(WaitForSingleObjectEx));
    }
    if timing {
        exports.push(hle_export!(SetEvent));
        exports.push(hle_export!(ReleaseSemaphore));
        exports.push(hle_export!(ReleaseMutex));
        exports.push(hle_export!(WaitForMultipleObjects));
        exports.push(hle_export!(WaitForMultipleObjectsEx));
    }

    HleModule {
        name: "waits",
        dlls: &["kernel32.dll", "kernelbase.dll", "api-ms-win-core-synch-*"],
        exports,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wake_sites_are_image_relative_and_polls_never_read_arrays() {
        let frames = [1usize,100,301,120,202,140].map(|p| p as *mut std::ffi::c_void);
        assert_eq!(relative_sites(100, 201, &frames), [20,102]);
        assert_eq!(relative_sites(100, 50, &frames[..4]), [20,0]);
        assert_eq!(observed(1,0,0,1,|| panic!(),|| 7),7);
        assert_eq!(observed(1,1,1,1,|| panic!(),|| 8),8);
        assert_eq!(one_key(std::ptr::null()),0);
        let handle = 65usize as HANDLE;
        assert_eq!(one_key(&handle),65);
    }
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, ReleaseMutex, SetEvent,
    };

    #[test]
    fn observed_waits_preserve_event_consumption_order_and_errors() {
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_INVALID_HANDLE, WAIT_FAILED};
        // SAFETY: two distinct local auto-reset events. Only the second
        // starts signalled. Close both after the final synchronous wait.
        unsafe {
            let a = CreateEventW(std::ptr::null(), 0, 0, std::ptr::null());
            let b = CreateEventW(std::ptr::null(), 0, 1, std::ptr::null());
            assert!(!a.is_null() && !b.is_null());
            let pair = [a,b];
            assert_eq!(WaitForMultipleObjects(2, pair.as_ptr(), 0, 10), WAIT_OBJECT_0 + 1);
            assert_eq!(WaitForSingleObject(b, 0), WAIT_TIMEOUT);
            assert_ne!(SetEvent(a), 0);
            assert_ne!(SetEvent(b), 0);
            assert_eq!(WaitForMultipleObjectsEx(2, pair.as_ptr(), 1, 10, 0), WAIT_OBJECT_0);
            assert_eq!(WaitForSingleObjectEx(a, 0, 1), WAIT_TIMEOUT);
            assert_eq!(WaitForSingleObject(b, 1), WAIT_TIMEOUT);
            assert_eq!(WaitForSingleObject(std::ptr::null_mut(), 5), WAIT_FAILED);
            assert_eq!(GetLastError(), ERROR_INVALID_HANDLE);
            CloseHandle(b);
            CloseHandle(a);
        }
    }

    #[test]
    fn spin_setting_is_off_by_default_and_bounded() {
        assert_eq!(parse_wait_spin_us(None), 0);
        assert_eq!(parse_wait_spin_us(Some("0")), 0);
        assert_eq!(parse_wait_spin_us(Some(" 50 ")), 50);
        assert_eq!(parse_wait_spin_us(Some("200")), 200);
        assert_eq!(parse_wait_spin_us(Some("201")), MAX_WAIT_SPIN_US);
        assert_eq!(parse_wait_spin_us(Some("not-a-number")), 0);
    }

    #[test]
    fn signaled_poll_result_is_returned_without_a_second_wait() {
        let mut calls = Vec::new();
        let result = wait_with_spin(100, 50, |timeout| {
            calls.push(timeout);
            WAIT_OBJECT_0
        });

        assert_eq!(result, WAIT_OBJECT_0);
        assert_eq!(calls, [0]);
    }

    #[test]
    fn zero_timeout_is_not_extended_by_the_spin_window() {
        let mut calls = Vec::new();
        let result = wait_with_spin(0, 50, |timeout| {
            calls.push(timeout);
            WAIT_TIMEOUT
        });

        assert_eq!(result, WAIT_TIMEOUT);
        assert_eq!(calls, [0]);
    }

    #[test]
    fn disabled_spin_uses_the_original_timeout_once() {
        let mut calls = Vec::new();
        let result = wait_with_spin(17, 0, |timeout| {
            calls.push(timeout);
            WAIT_TIMEOUT
        });

        assert_eq!(result, WAIT_TIMEOUT);
        assert_eq!(calls, [17]);
    }

    #[test]
    fn final_wait_keeps_the_callers_original_timeout() {
        for original_timeout in [17, u32::MAX] {
            let mut calls = Vec::new();
            let result = wait_with_spin(original_timeout, 1, |timeout| {
                calls.push(timeout);
                if timeout == 0 {
                    WAIT_TIMEOUT
                } else {
                    WAIT_OBJECT_0
                }
            });

            assert_eq!(result, WAIT_OBJECT_0);
            assert_eq!(calls.first(), Some(&0));
            assert_eq!(calls.last(), Some(&original_timeout));
        }
    }

    #[test]
    fn non_timeout_statuses_are_returned_without_retrying() {
        for status in [0x80, u32::MAX] {
            let mut calls = 0;
            let result = wait_with_spin(17, 50, |_| {
                calls += 1;
                status
            });

            assert_eq!(result, status);
            assert_eq!(calls, 1);
        }
    }

    #[test]
    fn alertable_waits_bypass_polling() {
        let mut calls = Vec::new();
        let result = wait_ex_with_spin(17, 50, 1, |timeout, alertable| {
            calls.push((timeout, alertable));
            WAIT_TIMEOUT
        });

        assert_eq!(result, WAIT_TIMEOUT);
        assert_eq!(calls, [(17, 1)]);
    }

    #[test]
    fn auto_reset_event_poll_consumes_the_signal_exactly_once() {
        // SAFETY: create and close an event owned by this test.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        assert!(!event.is_null());
        // SAFETY: event is valid and owned by this test.
        assert_ne!(unsafe { SetEvent(event) }, 0);

        let result = wait_ex_with_spin(u32::MAX, 50, 0, |timeout, alertable| unsafe {
            host_wait_for_single_object_ex(event, timeout, alertable)
        });
        assert_eq!(result, WAIT_OBJECT_0);

        // The successful poll was the caller's wait and consumed the auto-reset
        // signal; it must not be consumed a second time.
        // SAFETY: event remains valid until CloseHandle below.
        assert_eq!(
            unsafe { host_wait_for_single_object(event, 0) },
            WAIT_TIMEOUT
        );
        // SAFETY: close the handle created above.
        assert_ne!(unsafe { CloseHandle(event) }, 0);
    }

    #[test]
    fn abandoned_mutex_result_is_returned_and_ownership_is_granted_once() {
        // SAFETY: create and close a mutex owned by this test.
        let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, std::ptr::null()) };
        assert!(!mutex.is_null());

        let mutex_handle = mutex as usize;
        let owner = std::thread::spawn(move || {
            // SAFETY: the parent keeps the mutex handle open until this thread joins.
            assert_eq!(
                unsafe { host_wait_for_single_object(mutex_handle as HANDLE, u32::MAX) },
                WAIT_OBJECT_0
            );
            // Exiting while owning the mutex deliberately makes it abandoned.
        });
        owner.join().expect("mutex owner thread");

        let mut calls = Vec::new();
        let result = wait_ex_with_spin(1_000, 50, 0, |timeout, alertable| {
            calls.push(timeout);
            // SAFETY: the mutex remains valid and is not owned by another thread.
            unsafe { host_wait_for_single_object_ex(mutex, timeout, alertable) }
        });

        assert_eq!(result, 0x80); // WAIT_ABANDONED_0
        assert_eq!(calls, [0]);
        // SAFETY: WAIT_ABANDONED granted ownership to this thread.
        assert_ne!(unsafe { ReleaseMutex(mutex) }, 0);
        // SAFETY: close the mutex created above.
        assert_ne!(unsafe { CloseHandle(mutex) }, 0);
    }

    #[test]
    fn signal_after_the_spin_window_is_seen_by_the_final_wait() {
        // SAFETY: create an event shared with the signaling test thread.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        assert!(!event.is_null());

        let signal_handle = event as usize;
        let signaler = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            // SAFETY: the parent keeps the event alive until this thread joins.
            assert_ne!(unsafe { SetEvent(signal_handle as HANDLE) }, 0);
        });

        let result = wait_ex_with_spin(1_000, 50, 0, |timeout, alertable| unsafe {
            host_wait_for_single_object_ex(event, timeout, alertable)
        });
        assert_eq!(result, WAIT_OBJECT_0);
        signaler.join().expect("event signaler thread");

        // SAFETY: close the handle created above after the signaler has joined.
        assert_ne!(unsafe { CloseHandle(event) }, 0);
    }
}
