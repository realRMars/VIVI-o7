//! A large direct mesh draw may use the small output declaration if every
//! group acknowledges that its allocation fits. The probe writes only
//! list-owned scratch. Both predicated variants use the original dispatch
//! dimensions, root data and targets in the original draw's place.

use std::{mem::ManuallyDrop, sync::{Once, OnceLock}};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;

use crate::host::HostList;

pub(crate) struct Variants {
    pub(crate) probe: ID3D12PipelineState,
    pub(crate) small: ID3D12PipelineState,
    pub(crate) counter_param: u32,
}

/// Only the mesh programs covered by the local translation audit. Keep the
/// experiment opt-in until the added GPU work is measured in gameplay.
pub(crate) fn wanted(hash: &str) -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        larp_core::switch::on("LARP_MESH_CAPACITY") && !crate::host::on_wine()
            && larp_shader::emit::host_nvidia()
    }) && (counted_only(hash) || matches!(hash,
        "45f081396c2c59ba" | "a6a6702e5c2a8ba9"
        | "df4b2c7798c14c90" | "adc5c689b0552cc2"
    ))
}

/// Runs 552 and 553 peaked at 521 groups, below the probe floor of 4096.
/// Also use the counted output on the two mesh stages paired with the hot
/// pixel family. No second draw, probe PSO or additional root UAV needed.
pub(crate) fn counted_only(hash: &str) -> bool {
    // Run 554's catalogue also validated 52 counted PSOs across the
    // following two stages. The extra classification passes were unused.
    family_mesh(hash) || matches!(hash, "18bbb989c875c8fb" | "fd08d25a8c755b78"
        | "0a2ea81ca59d6510" | "29f7805ffefc2e63")
}

pub(crate) fn family_mesh(hash: &str) -> bool {
    matches!(hash, "674e860f9713b8ce" | "dbbc6ccc56963935")
}

pub(crate) fn family_pair(mesh: &str, pixel: &str) -> bool {
    family_mesh(mesh) && pixel == "3b8e20bfbc47af72"
}

#[test]
fn family_gate_requires_both_audited_stages() {
    for key in ["674e860f9713b8ce", "dbbc6ccc56963935"] {
        assert!(counted_only(key));
        assert!(family_pair(key, "3b8e20bfbc47af72"));
        assert!(!family_pair(key, ""));
        assert!(!family_pair(key, "3b8e20bfbc47af73"));
    }
    assert!(!family_pair("18bbb989c875c8fb", "3b8e20bfbc47af72"));
}

#[test]
fn counted_route_excludes_unproved_meeting_and_keeps_original_variants() {
    assert!(!wanted("ff2afa5e9a460ff0")); // no common meeting before all exports
    for id in ["45f081396c2c59ba", "df4b2c7798c14c90", "adc5c689b0552cc2", "a6a6702e5c2a8ba9"] {
        assert!(!counted_only(id));
    }
    for id in ["0a2ea81ca59d6510", "29f7805ffefc2e63"] {
        assert!(counted_only(id) && !family_mesh(id));
    }
    assert!(counted_only("fd08d25a8c755b78") && counted_only("18bbb989c875c8fb"));
}

/// The amortisation floor measured on the RTX 3070. Use the direct call's
/// dimensions to reject small draws before recording any GPU commands.
pub(crate) const MIN_GROUPS: u32 = 4096;
const SEED_OFFSET: u64 = 16;
const ALLOCATION: u64 = 32;
const INDIRECT: D3D12_BARRIER_SYNC = D3D12_BARRIER_SYNC_EXECUTE_INDIRECT;

// 546 recorded both counted paths but no probes. Count recorded commands,
// not GPU predicate outcomes or indirect argument contents. A single bin
// per command keeps a consistent denominator at the rolling report boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Bin {
    Zero, One, To31, To127, To511, To2047, BelowFloor,
    WrongBinding, NoVariants, NoResources, Probe, Indirect,
}

const BINS: usize = Bin::Indirect as usize + 1;
// Run 553 counted 62 million mesh commands. Share the recorder lane
// assignment with frame timing so these increments do not bounce the same
// cache line between threads. Counts remain cumulative across reports.
#[repr(align(64))]
struct Counts([[AtomicU64; BINS]; 2]);
impl Counts {
    const EMPTY: Self = Self([const { [const { AtomicU64::new(0) }; BINS] }; 2]);
}
static COMMANDS: [Counts; crate::framewaits::LANES] =
    [const { Counts::EMPTY }; crate::framewaits::LANES];

fn count(exact: bool, bin: Bin) {
    COMMANDS[crate::framewaits::lane()].0[usize::from(exact)][bin as usize].fetch_add(1, Relaxed);
}

fn totals(lanes: &[Counts]) -> [[u64; BINS]; 2] {
    let mut out = [[0_u64; BINS]; 2];
    for lane in lanes {
        for (dst, src) in out.iter_mut().zip(&lane.0) {
            for (n, counter) in dst.iter_mut().zip(src) { *n += counter.load(Relaxed); }
        }
    }
    out
}

#[test]
fn mesh_counters_stay_cumulative_across_lanes() {
    let lanes = [Counts::EMPTY, Counts::EMPTY];
    lanes[1].0[0][Bin::One as usize].store(4, Relaxed);
    for lane in &lanes { lane.0[1][Bin::Indirect as usize].store(7, Relaxed); }
    let t = totals(&lanes);
    assert_eq!(t[0][Bin::One as usize], 4);
    assert_eq!(t[1][Bin::Indirect as usize], 14);
    assert_eq!(t, totals(&lanes));
}
static PEAK: AtomicU32 = AtomicU32::new(0);

fn direct_bin(groups: u32, bound: bool, variants: bool, probed: bool) -> Bin {
    match groups {
        0 => Bin::Zero,
        1 => Bin::One,
        2..=31 => Bin::To31,
        32..=127 => Bin::To127,
        128..=511 => Bin::To511,
        512..=2047 => Bin::To2047,
        n if n < MIN_GROUPS => Bin::BelowFloor,
        _ if !bound => Bin::WrongBinding,
        _ if !variants => Bin::NoVariants,
        _ if !probed => Bin::NoResources,
        _ => Bin::Probe,
    }
}

/// One relaxed increment per recorded mesh command with card timing on.
/// A probe's ultimate 32/128 decision lives entirely on the GPU.
pub(crate) fn note_direct(groups: u32, bound: bool, variants: bool, probed: bool, counted: bool) {
    if !crate::cardzones::times() { return; }
    let bin = direct_bin(groups, bound, variants, probed);
    let exact = groups != 0 && bound && !probed && counted;
    count(exact, bin);
    if groups > PEAK.load(Relaxed) {
        PEAK.fetch_max(groups, Relaxed);
    }
}

pub(crate) fn note_indirect(counted: bool) {
    if crate::cardzones::times() {
        count(counted, Bin::Indirect);
    }
}

pub(crate) fn report(frames: f64) {
    use Bin::*;
    let [ordinary, exact] = totals(&COMMANDS);
    let total = |bin: Bin| ordinary[bin as usize] + exact[bin as usize];
    let direct = ordinary[..Indirect as usize].iter().sum::<u64>();
    let counted_direct = exact[..Indirect as usize].iter().sum::<u64>();
    let indirect = total(Indirect);
    if direct + counted_direct + indirect == 0 { return; }
    tracing::info!(target: "larp_gpu::host",
        window_frames = frames as u64, direct = direct + counted_direct, counted_direct,
        indirect, counted_indirect = exact[Indirect as usize], max_groups = PEAK.load(Relaxed),
        groups_0 = total(Zero), groups_1 = total(One), groups_2_31 = total(To31),
        groups_32_127 = total(To127), groups_128_511 = total(To511),
        groups_512_2047 = total(To2047), groups_2048_4095 = total(BelowFloor),
        floor = MIN_GROUPS, wrong_binding = total(WrongBinding), no_variants = total(NoVariants),
        no_resources = total(NoResources), probes = total(Probe),
        "mesh capacity: cumulative recorded commands");
}

#[test]
fn mesh_direct_size_bins_and_eligible_skips_are_disjoint() {
    use Bin::*;
    for (lo, hi, expected) in [(0, 0, Zero), (1, 1, One), (2, 31, To31), (32, 127, To127),
        (128, 511, To511), (512, 2047, To2047), (2048, MIN_GROUPS - 1, BelowFloor)] {
        assert_eq!(direct_bin(lo, true, true, false), expected);
        assert_eq!(direct_bin(hi, false, false, false), expected);
    }
    for n in [MIN_GROUPS, 65_535] {
        assert_eq!(direct_bin(n, false, false, false), WrongBinding);
        assert_eq!(direct_bin(n, true, false, false), NoVariants);
        assert_eq!(direct_bin(n, true, true, false), NoResources);
        assert_eq!(direct_bin(n, true, true, true), Probe);
    }
}

/// Records a probe and one rendering of the caller's direct dispatch.
/// False means the caller can record the ordinary direct dispatch.
pub(crate) fn record(
    list: &HostList,
    mesh: &ID3D12GraphicsCommandList6,
    variants: &Variants,
    normal: &ID3D12PipelineState,
    groups: u32,
) -> bool {
    if !(MIN_GROUPS..=65535).contains(&groups) {
        return false;
    }
    let Some(signature) = crate::draw::host_signature(10, 12) else { return false };
    let Some((args, offset, _, data)) = list.scratch_view(24) else { return false };
    let Some((scratch, start)) = list.indirect_slot(ALLOCATION) else { return false };
    let at = start.next_multiple_of(16);
    let l = &list.list;
    list.keep(&variants.small);
    list.keep(&variants.probe);
    list.keep(&scratch);
    // SAFETY: an open direct list with the caller's graphics state and
    // root signature in place. The mapped 24 bytes and card scratch
    // outlive its commands. Only the probe can change the seeded predicate.
    unsafe {
        data.cast::<[u32; 6]>().write([groups, 1, 1, 0, groups, 0]);
        l.CopyBufferRegion(&scratch, at, &*args, offset + SEED_OFFSET, 8);
        scratch_barrier(&list.list7, &scratch, INDIRECT | D3D12_BARRIER_SYNC_COPY,
            D3D12_BARRIER_SYNC_VERTEX_SHADING,
            D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT | D3D12_BARRIER_ACCESS_COPY_DEST,
            D3D12_BARRIER_ACCESS_UNORDERED_ACCESS);
        l.SetPipelineState(&variants.probe);
        l.SetGraphicsRootUnorderedAccessView(variants.counter_param, scratch.GetGPUVirtualAddress() + at);
        mesh.DispatchMesh(groups, 1, 1);
        scratch_barrier(&list.list7, &scratch, D3D12_BARRIER_SYNC_VERTEX_SHADING,
            INDIRECT, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT);

        l.SetPredication(&scratch, at, D3D12_PREDICATION_OP_NOT_EQUAL_ZERO);
        l.SetPipelineState(&variants.small);
        l.ExecuteIndirect(signature.as_ref(), 1, &*args, offset, None, 0);
        l.SetPredication(&scratch, at, D3D12_PREDICATION_OP_EQUAL_ZERO);
        l.SetPipelineState(normal);
        l.ExecuteIndirect(signature.as_ref(), 1, &*args, offset, None, 0);
        l.SetPredication(None, 0, D3D12_PREDICATION_OP_EQUAL_ZERO);
    }
    static FIRST_PROBE: Once = Once::new();
    FIRST_PROBE.call_once(|| tracing::info!(target: "larp_gpu::host", groups,
        "mesh capacity: recorded a direct-draw probe"));
    true
}

pub(crate) fn scratch_barrier(
    list: &ID3D12GraphicsCommandList7,
    scratch: &ID3D12Resource,
    before: D3D12_BARRIER_SYNC,
    after: D3D12_BARRIER_SYNC,
    access_before: D3D12_BARRIER_ACCESS,
    access_after: D3D12_BARRIER_ACCESS,
) {
    let buffer = D3D12_BUFFER_BARRIER {
        SyncBefore: before,
        SyncAfter: after,
        AccessBefore: access_before,
        AccessAfter: access_after,
        // SAFETY: borrow a live D3D12 resource for the barrier. This copy
        // of its interface pointer must neither AddRef nor Release.
        pResource: ManuallyDrop::new(Some(unsafe { std::mem::transmute_copy(scratch) })),
        Offset: 0,
        Size: u64::MAX,
    };
    // SAFETY: the buffer barrier description lives through this call, on
    // the direct list on which the argument and probe writes were recorded.
    unsafe {
        list.Barrier(&[D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_BUFFER,
            NumBarriers: 1,
            Anonymous: D3D12_BARRIER_GROUP_0 { pBufferBarriers: &buffer },
        }]);
    }
}

#[cfg(test)]
pub(crate) fn test_predicate_stride() -> u64 {
    ALLOCATION
}
