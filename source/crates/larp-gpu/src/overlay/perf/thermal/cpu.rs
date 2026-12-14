//! Optional HWiNFO Sensors SM2. Use the original CPU group and English
//! flag labels. Never infer HTC from a frequency drop or a hot reading.
use super::State;
use std::ffi::c_void;

const HEAD: usize = 44;
const MAX_BYTES: usize = 4 << 20;
type Handle = *mut c_void;
#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn MapViewOfFile(h: Handle, access: u32, high: u32, low: u32, bytes: usize) -> *const c_void;
    fn UnmapViewOfFile(p: *const c_void) -> i32;
    fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    fn ReleaseMutex(h: Handle) -> i32;
    fn CloseHandle(h: Handle) -> i32;
}

struct Owned(Handle);
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: this non-null handle came from one successful Open call.
        unsafe { CloseHandle(self.0); }
    }
}
struct Held(Owned);
impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: constructed only after acquiring this mutex on this thread.
        unsafe { ReleaseMutex(self.0.0); }
    }
}
fn name(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
fn copy_view(file: &Owned, to: &mut [u8]) -> Option<()> {
    // SAFETY: FILE_MAP_READ, exactly the requested bounded range or failure.
    let p = unsafe { MapViewOfFile(file.0, 4, 0, 0, to.len()) };
    if p.is_null() { return None; }
    // SAFETY: the producer's mutex is held, the mapping cannot overlap
    // our private buffer and no reference to mapped bytes escapes.
    unsafe {
        std::ptr::copy_nonoverlapping(p.cast::<u8>(), to.as_mut_ptr(), to.len());
        UnmapViewOfFile(p);
    }
    Some(())
}

fn field(b: &[u8], pos: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(pos..pos + 4)?.try_into().ok()?) as usize)
}
fn bounds(h: &[u8]) -> Option<usize> {
    if h.get(..4)? != b"HWiS" || field(h,4)? == 0 { return None; }
    let (s, stride, count) = (field(h,20)?,field(h,24)?,field(h,28)?);
    let (r, step, n) = (field(h,32)?,field(h,36)?,field(h,40)?);
    if s < HEAD || stride < 264 || count == 0 || step < 316 || n == 0
        || s.checked_add(stride.checked_mul(count)?)? > r { return None; }
    let end = r.checked_add(step.checked_mul(n)?)?;
    (end <= MAX_BYTES).then_some(end)
}
fn label(bytes: &[u8]) -> &[u8] {
    bytes.split(|&b| b == 0).next().unwrap_or_default()
}

fn decode(data: &[u8], now: u64) -> Option<State> {
    let end = bounds(data)?;
    let poll = u64::from_le_bytes(data.get(12..20)?.try_into().ok()?);
    if poll == 0 || poll > now.saturating_add(1) || now.saturating_sub(poll) > 6 { return None; }
    let (s, stride, count) = (field(data,20)?,field(data,24)?,field(data,28)?);
    let (r, step) = (field(data,32)?,field(data,36)?);
    let mut seen_htc = false;
    let mut state = State::Clear;
    for row in data.get(r..end)?.chunks_exact(step) {
        let id = field(row,4)?;
        if id >= count { continue; }
        let base = s + id * stride + 8;
        if !label(&data[base..base+128]).starts_with(b"CPU [#") { continue; }
        let flag = match label(&row[12..140]) {
            b"Thermal Throttling (HTC)" => { seen_htc = true; State::Htc }
            b"Thermal Throttling (PROCHOT CPU)" => State::Limit,
            b"Thermal Throttling (PROCHOT EXT)" => State::External,
            _ => continue,
        };
        // SM2 current value only. The adjacent min/max fields are historical.
        let value = f64::from_le_bytes(row[284..292].try_into().ok()?);
        if value == 1.0 { state = state.max(flag); }
        else if value != 0.0 { return None; }
    }
    (seen_htc || state != State::Clear).then_some(state)
}
fn snapshot(bytes: &mut Vec<u8>) -> Option<()> {
    let sm = name("Global\\HWiNFO_SENS_SM2");
    let gate = name("Global\\HWiNFO_SM2_MUTEX");
    // SAFETY: names are NUL terminated. Open existing objects only.
    let f = unsafe { OpenFileMappingW(4,0,sm.as_ptr()) };
    if f.is_null() { return None; }
    let file = Owned(f);
    // SAFETY: SYNCHRONIZE and MUTEX_MODIFY_STATE suffice for wait/release.
    let h = unsafe { OpenMutexW(0x00100001,0,gate.as_ptr()) };
    if h.is_null() { return None; }
    let mutex = Owned(h);
    // SAFETY: owned handle. Never block the sensor producer for a sample.
    let wait = unsafe { WaitForSingleObject(h,0) };
    if !matches!(wait,0 | 0x80) { return None; }
    let _held = Held(mutex);
    if wait != 0 { return None; }
    let mut header = [0; HEAD];
    copy_view(&file, &mut header)?;
    bytes.resize(bounds(&header)?,0);
    copy_view(&file, bytes)?;
    (bytes[..HEAD] == header).then_some(())
}
pub(super) fn read(bytes: &mut Vec<u8>) -> Option<State> {
    snapshot(bytes)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    decode(bytes,now)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example(flag: &str, value: f64, stride: u32) -> Vec<u8> {
        let mut b = vec![0; 312+stride as usize];
        b[..4].copy_from_slice(b"HWiS");
        b[12..20].copy_from_slice(&1000u64.to_le_bytes());
        for (offset,v) in [(4,2u32),(20,48),(24,264),(28,1),(32,312),(36,stride),(40,1)] {
            b[offset..offset+4].copy_from_slice(&v.to_le_bytes());
        }
        b[56..64].copy_from_slice(b"CPU [#0]");
        b[324..324+flag.len()].copy_from_slice(flag.as_bytes());
        b[596..604].copy_from_slice(&value.to_le_bytes());
        b[612..620].copy_from_slice(&1f64.to_le_bytes());
        b
    }
    #[test]
    fn thermal_current_over_max_and_external_is_distinct() {
        for stride in [316,460] {
            for (label,value,want) in [
                ("Thermal Throttling (HTC)",0.0,Some(State::Clear)),
                ("Thermal Throttling (HTC)",1.0,Some(State::Htc)),
                ("Thermal Throttling (PROCHOT CPU)",1.0,Some(State::Limit)),
                ("Thermal Throttling (PROCHOT EXT)",1.0,Some(State::External)),
                ("Thermal Throttling (PROCHOT EXT)",0.0,None),
                ("Thermal Limit",1.0,None),
                ("Thermal Throttling (HTC)",f64::NAN,None),
            ] {
                assert_eq!(decode(&example(label,value,stride),1002),want);
            }
        }
    }
    #[test]
    fn thermal_stale_truncated_unrelated_or_malformed_means_unknown() {
        let mut b = example("Thermal Throttling (HTC)",0.0,460);
        for len in 0..b.len() { assert_eq!(decode(&b[..len],1001),None); }
        assert_eq!(decode(&b,1007),None);
        assert_eq!(decode(&b,998),None);
        b[56]=b'G';
        assert_eq!(decode(&b,1000),None);
        b[56]=b'C';
        b[40..44].fill(0xff);
        assert_eq!(decode(&b,1000),None);
        b[..4].copy_from_slice(b"DEAD");
        assert_eq!(decode(&b,1000),None);
    }
}
