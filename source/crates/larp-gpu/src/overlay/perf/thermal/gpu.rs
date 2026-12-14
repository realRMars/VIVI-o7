//! Read only the current NVML thermal limit bits. Driver calls stay on the HUD
//! sensor worker. No NVIDIA device, ambiguous adapter or failed query means N/A.
use std::ffi::{c_char, c_void};
use std::ptr::null_mut;

type Handle = *mut c_void;
type Control = unsafe extern "C" fn() -> i32;
type Count = unsafe extern "C" fn(*mut u32) -> i32;
type ByIndex = unsafe extern "C" fn(u32, *mut Handle) -> i32;
type Reasons = unsafe extern "C" fn(Handle, *mut u64) -> i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(buf: *mut u16, size: u32) -> u32;
    fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
    fn GetProcAddress(module: Handle, name: *const c_char) -> *mut c_void;
    fn FreeLibrary(module: Handle) -> i32;
}

// NVML's SwThermalSlowdown and HwThermalSlowdown. The generic HwSlowdown
// flag can also mean power braking and is insufficient evidence by itself.
const THERMAL: u64 = 0x20 | 0x40;

fn status(supported: u64, current: u64) -> Option<bool> {
    let mask = supported & THERMAL;
    (mask != 0).then_some(current & mask != 0)
}

struct Library {
    module: Handle,
    shutdown: Option<Control>,
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: each instance owns a successful load, and only a successful
        // init sets shutdown. No function pointer is used after this drop.
        unsafe {
            if let Some(shutdown) = self.shutdown { shutdown(); }
            FreeLibrary(self.module);
        }
    }
}

pub(super) struct Gpu {
    _library: Library,
    device: Handle,
    supported: u64,
    current: Reasons,
}

impl Gpu {
    pub(super) fn open() -> Option<Self> {
        const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;
        // Use the Windows system directory for NVML and its dependencies.
        let mut path = vec![0u16; 260];
        // SAFETY: writable buffer with capacity in UTF-16 units as requested.
        let len = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
        if len == 0 || len >= path.len() { return None; }
        path.truncate(len);
        path.extend("\\nvml.dll\0".encode_utf16());
        // SAFETY: absolute NUL-terminated path, reserved argument is null.
        let module = unsafe {
            LoadLibraryExW(path.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32)
        };
        if module.is_null() { return None; }
        let mut library = Library { module, shutdown: None };
        macro_rules! bind {
            ($ty:ty, $($name:expr),+) => {{
                let address = [$($name),+].iter().find_map(|name| {
                    // SAFETY: module lives through the query, name is a C string.
                    let ptr = unsafe { GetProcAddress(module, name.as_ptr()) };
                    (!ptr.is_null()).then_some(ptr)
                })?;
                // SAFETY: these NVML exports have the exact C signatures listed
                // above. Older "ThrottleReasons" names use the identical ABI.
                unsafe { std::mem::transmute::<*mut c_void, $ty>(address) }
            }};
        }
        let init = bind!(Control, c"nvmlInit_v2");
        let shutdown = bind!(Control, c"nvmlShutdown");
        let count = bind!(Count, c"nvmlDeviceGetCount_v2");
        let by_index = bind!(ByIndex, c"nvmlDeviceGetHandleByIndex_v2");
        let support = bind!(Reasons, c"nvmlDeviceGetSupportedClocksEventReasons", c"nvmlDeviceGetSupportedClocksThrottleReasons");
        let current = bind!(Reasons, c"nvmlDeviceGetCurrentClocksEventReasons", c"nvmlDeviceGetCurrentClocksThrottleReasons");
        let mut devices = 0;
        let mut device = null_mut();
        let mut supported = 0;
        // SAFETY: the library remains loaded, out-parameters are writable,
        // and only the sole successfully resolved adapter is queried.
        unsafe {
            if init() != 0 { return None; }
            library.shutdown = Some(shutdown);
            if count(&mut devices) != 0 || devices != 1
                || by_index(0, &mut device) != 0 || device.is_null()
                || support(device, &mut supported) != 0 || supported & THERMAL == 0
            {
                return None;
            }
        }
        Some(Self { _library: library, device, supported, current })
    }

    pub(super) fn read(&self) -> Option<bool> {
        let mut current = 0;
        // SAFETY: self keeps the driver and its NVML reference alive. NVML
        // reports device loss as an error. Do not show a stale green light.
        if unsafe { (self.current)(self.device, &mut current) } != 0 { return None; }
        status(self.supported, current)
    }
}

#[test]
fn thermal_gpu_distinguishes_power_idle_and_unknown() {
    assert_eq!(status(0, 0), None);
    assert_eq!(status(0x8c, 0x08), None);
    assert_eq!(status(u64::MAX, 0x9f), Some(false));
    assert_eq!(status(THERMAL, 0), Some(false));
    assert_eq!(status(THERMAL, 0x24), Some(true));
    assert_eq!(status(THERMAL, 0xc0), Some(true));
    assert_eq!(status(0x20, 0x40), Some(false));
}
