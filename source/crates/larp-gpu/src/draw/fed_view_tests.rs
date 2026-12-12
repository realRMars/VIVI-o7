//! Time the original and reused descriptor paths on the same D3D12 device.

use super::{HeldResource, HostList, ResourceType, State, readable};
use crate::descriptor::host::HostHeap;
use std::hint::black_box;
use std::time::{Duration, Instant};

const REPEATED_VIEWS: usize = 32;
const BINDS: usize = 2_560;
const BYTES: usize = 131_072;

fn record_uncached(state: &mut State, list: &HostList, heap: &HostHeap, key: usize, handle: u64) -> Option<u32> {
    let view = crate::descriptor::view(handle)?;
    let index = state.single(key, heap)?;
    if let Some(resource) = heap.make_held(index, &view) {
        state.held.push(HeldResource(resource));
    }
    readable(list, ResourceType::Srv, &view, None);
    crate::tablefill::add(crate::tablefill::N::ByteViews, 1);
    Some(index)
}

fn write_view(handle: u64, start: u64, first: u32) {
    let mut resource = [0u32; 14];
    resource[0] = 1; // Buffer.
    resource[4] = BYTES as u32;
    let mut desc = [0u32; 16];
    desc[..9].copy_from_slice(&[39, 1, 0x1688, 0, first, 0, 8, 0, 1]);
    desc[10] = start as u32;
    desc[11] = (start >> 32) as u32;
    crate::descriptor::create_placed_srv(std::ptr::null(), &resource, &desc, handle);
}

#[test]
#[ignore = "needs a hardware D3D12 adapter and a fresh process for the fed heap"]
fn fed_srv_reuse_records_fewer_views_on_hardware() {
    let gpu = crate::host::host().expect("a D3D12 host");
    eprintln!("Adapter: {}", crate::host::wait_test_support::adapter_name(gpu));
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
    // The packed record holds 40 address bits, like the runtime's own
    // title heap. Keep the synthetic heap mapped for this isolated process.
    const START: usize = 0x30_0000_0000;
    // SAFETY: reserve a fresh aligned range at an address the record can encode.
    let pointer = unsafe {
        VirtualAlloc(START as *const _, BYTES, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE)
    };
    assert_eq!(pointer as usize, START, "a synthetic title heap below 1 TiB");
    // SAFETY: the selected range is committed and this is its only writer.
    let memory = unsafe { std::slice::from_raw_parts_mut(pointer.cast::<u8>(), BYTES) };
    memory.fill(0x5a);
    let start = START as u64;
    crate::shadow::test_feed_graphics_heap(memory);
    let heap = crate::descriptor::test_recording_heap(BINDS as u32);
    let key = std::ptr::from_ref(heap.as_ref()) as usize;
    let host_heap = heap.host().expect("a shader-visible host heap");
    let handles: Vec<_> = (0..BINDS as u32).map(|i| {
        let handle = heap.handle(i).unwrap();
        write_view(handle, start, i * 8);
        let record = crate::descriptor::view_record(handle).unwrap();
        assert_eq!(crate::descriptor::stage::carried_bytes(&record), Some((start + u64::from(i) * 32, 32)));
        handle
    }).collect();

    let mut state = State::default();
    let list = gpu.new_list().expect("a host command list");
    let first = state.view_entry(&list, host_heap, key, handles[0], ResourceType::Srv).unwrap();
    assert_eq!(state.view_entry(&list, host_heap, key, handles[0], ResourceType::Srv), Some(first));
    assert_eq!(state.held.len(), 1);
    write_view(handles[0], start, 1024);
    assert_ne!(state.view_entry(&list, host_heap, key, handles[0], ResourceType::Srv), Some(first));
    assert_eq!(state.held.len(), 2);
    list.close();
    state.tables_done();
    assert!(state.fed_byte_views.is_empty());

    let list = gpu.new_list().expect("a new host command list");
    state.reset(std::ptr::null());
    assert!(state.fed_byte_views.is_empty());
    assert!(state.view_entry(&list, host_heap, key, handles[0], ResourceType::Srv).is_some());
    assert_eq!(state.held.len(), 1);
    list.close();
    state.tables_done();
    write_view(handles[0], start, 0);

    let record = |cached, inputs: &[u64]| {
        let mut state = State::default();
        let list = gpu.new_list().expect("a fresh host command list");
        let begin = Instant::now();
        for i in 0..BINDS {
            let handle = inputs[i % inputs.len()];
            let index = if cached {
                state.view_entry(&list, host_heap, key, handle, ResourceType::Srv)
            } else {
                record_uncached(&mut state, &list, host_heap, key, handle)
            };
            black_box(index.expect("a recorded descriptor"));
        }
        let elapsed = begin.elapsed();
        assert_eq!(state.held.len(), if cached { inputs.len() } else { BINDS });
        list.close();
        state.tables_done();
        elapsed
    };

    for inputs in [&handles[..REPEATED_VIEWS], &handles[..]] {
        record(false, inputs);
        record(true, inputs);
        let mut times = [Vec::<Duration>::new(), Vec::<Duration>::new()];
        for cached in [false, true, true, false, false, true, true, false] {
            times[usize::from(cached)].push(record(cached, inputs));
        }
        for cases in &mut times {
            cases.sort_unstable();
        }
        let middle = |cases: &[Duration]| (cases[1].as_secs_f64() + cases[2].as_secs_f64()) * 0.5;
        let baseline = middle(&times[0]) * 1000.0;
        let candidate = middle(&times[1]) * 1000.0;
        let distinct = inputs.len();
        eprintln!(
            "Synthetic {BINDS} binds, view writes {BINDS} -> {distinct}, median recording {baseline:.3} -> {candidate:.3} ms"
        );
    }
}
