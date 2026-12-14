//! Run 549 recorded 256 single-record indirect depth calls per frame in a
//! 56 ms interval, fewer than in several much faster windows. Count shader
//! work on a sparse sample. Use the list's existing readback and retirement
//! path, never waiting on the GPU or fetching indirect arguments on the CPU.

use super::{HostList, Marks, OnList, Stamps, Sum, DepthStart};
use std::collections::HashMap;
use std::sync::{OnceLock, atomic::{AtomicU64, Ordering}};
use windows::Win32::Graphics::Direct3D12::*;

#[derive(Default, Debug, Clone, Copy, Eq, Hash, PartialEq)]
pub(crate) struct DepthVariant {
    pub(crate) compare: i32,
    pub(crate) write: i32,
    pub(crate) cull: i32,
    pub(crate) bias: i32,
    pub(crate) slope: u32,
}

#[derive(Default, Debug, Clone, Copy, Eq, Hash, PartialEq)]
struct Target {
    width: u64,
    height: u32,
    format: i32,
    mip: u32,
    slice: u32,
    samples: u32,
    variant: DepthVariant,
}

#[derive(Clone, Copy)]
pub(crate) struct DepthMark {
    pub(super) area: DepthStart,
    target: Target,
}

impl From<DepthStart> for DepthMark {
    fn from(area: DepthStart) -> Self {
        Self { area, target: Target::default() }
    }
}

impl DepthMark {
    pub(crate) fn new(
        area: DepthStart, texture: Option<&ID3D12Resource>,
        view: Option<&D3D12_DEPTH_STENCIL_VIEW_DESC>, variant: DepthVariant,
    ) -> Self {
        let mut target = Target { variant, ..Default::default() };
        if let Some(texture) = texture {
            // SAFETY: the depth attachment is live at the binding site.
            let d = unsafe { texture.GetDesc() };
            target.width = d.Width;
            target.height = d.Height;
            target.format = d.Format.0;
            target.samples = d.SampleDesc.Count;
            if let Some(view) = view {
                if view.Format.0 != 0 {
                    target.format = view.Format.0;
                }
                // SAFETY: read only the union member selected by ViewDimension.
                (target.mip, target.slice) = unsafe {
                    match view.ViewDimension {
                        D3D12_DSV_DIMENSION_TEXTURE2D => (view.Anonymous.Texture2D.MipSlice, 0),
                        D3D12_DSV_DIMENSION_TEXTURE2DARRAY => {
                            let v = view.Anonymous.Texture2DArray;
                            (v.MipSlice, v.FirstArraySlice)
                        }
                        D3D12_DSV_DIMENSION_TEXTURE2DMSARRAY => (0, view.Anonymous.Texture2DMSArray.FirstArraySlice),
                        D3D12_DSV_DIMENSION_TEXTURE1D => (view.Anonymous.Texture1D.MipSlice, 0),
                        D3D12_DSV_DIMENSION_TEXTURE1DARRAY => {
                            let v = view.Anonymous.Texture1DArray;
                            (v.MipSlice, v.FirstArraySlice)
                        }
                        _ => (0, 0),
                    }
                };
            }
        }
        Self { area, target }
    }
}

const BARRIER: &str = "after depth: barrier";
const CLEAR: &str = "after depth: clear";
const TARGETS: &str = "after depth: output change";

pub(crate) enum DepthBoundary { Barrier, Clear, Targets }

/// Each boundary starts an interval until the next marker, not an isolated
/// cost for the API call. Never emit extra marks outside a tracked region.
#[inline]
pub(crate) fn depth_boundary(list: &HostList, kind: DepthBoundary) {
    if list.zones.depth_region.load(Ordering::Relaxed) != 0 {
        super::own(list, match kind {
            DepthBoundary::Barrier => BARRIER,
            DepthBoundary::Clear => CLEAR,
            DepthBoundary::Targets => TARGETS,
        });
    }
}

#[inline]
pub(super) fn region(zones: &OnList, name: &str, tracked: bool) {
    let active = zones.depth_region.load(Ordering::Relaxed) != 0;
    if tracked != active && !(active && matches!(name, BARRIER | CLEAR | TARGETS)) {
        zones.depth_region.store(u8::from(tracked), Ordering::Relaxed);
    }
}

type Stats = D3D12_QUERY_DATA_PIPELINE_STATISTICS;
pub(super) type MeshStats = D3D12_QUERY_DATA_PIPELINE_STATISTICS1;
fn offset() -> u64 { (super::limit() as u64 + 2) * 8 }

pub(super) fn buffer_bytes(count: u32) -> u64 {
    let bytes = u64::from(count) * 8;
    if bytes == offset() { bytes + size_of::<MeshStats>() as u64 } else { bytes }
}

// At most one probe per recorded list and 64 in flight per query type.
// Retain its slot through completion, including possible list replay, until
// the same reset/discard/drop that retires the timestamp record.
struct Pool {
    heap: ID3D12QueryHeap,
    kind: D3D12_QUERY_TYPE,
    free: AtomicU64,
}

fn reserve(free: &AtomicU64) -> Option<u32> {
    free.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |bits| {
        (bits != 0).then(|| bits & (bits - 1))
    }).ok().map(u64::trailing_zeros)
}

pub(super) struct Sample {
    pool: &'static Pool,
    slot: u32,
    at: u32,
    open: bool,
}

impl Drop for Sample {
    fn drop(&mut self) {
        self.pool.free.fetch_or(1 << self.slot, Ordering::Relaxed);
    }
}

fn begin(list: &ID3D12GraphicsCommandList, at: u32) -> Option<Sample> {
    begin_probe(list, at, false)
}

// The timestamp buffer has room for one result, shared with depth. Keep
// independent heaps, so a missing mesh counter never disables depth probes.
pub(super) fn mesh_sample(list: &ID3D12GraphicsCommandList, at: u32, partner: usize) -> Option<Sample> {
    // Alternate strides to break recurring draw patterns at the same
    // mean rate. A frequent partner cannot consume a rare one's turn.
    const N: usize = super::PARTNERS.len() + super::WATCH.len();
    static SEQUENCE: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
    let n = SEQUENCE[partner].fetch_add(1, Ordering::Relaxed);
    if partner >= super::PARTNERS.len() {
        // One existing slot per sampled list, at most. Dephase the eight
        // families without enabling an additional readback or waiting.
        if !matches!(n % 34, 0 | 15) { return None; }
    } else if !matches!(n % 134, 0 | 61) { return None; }
    begin_probe(list, at, true)
}

#[cfg(test)]
pub(super) fn force_mesh_for_test(list: &ID3D12GraphicsCommandList, at: u32) -> Option<Sample> {
    begin_probe(list, at, true)
}

fn begin_probe(list: &ID3D12GraphicsCommandList, at: u32, mesh: bool) -> Option<Sample> {
    static POOL: OnceLock<Option<Pool>> = OnceLock::new();
    static MESH_POOL: OnceLock<Option<Pool>> = OnceLock::new();
    // SAFETY: live open command list. Only direct lists record the measured draws.
    if unsafe { list.GetType() } != D3D12_COMMAND_LIST_TYPE_DIRECT { return None; }
    let pool = if mesh { &MESH_POOL } else { &POOL };
    let pool = pool.get_or_init(|| {
        let device = &crate::host::host()?.device;
        let (ty, kind) = if mesh {
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS9::default();
            // SAFETY: the feature selector, output structure and byte count agree.
            unsafe { device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS9,
                (&raw mut options).cast(), size_of_val(&options) as u32) }.ok()?;
            if !options.MeshShaderPipelineStatsSupported.as_bool() { return None; }
            (D3D12_QUERY_HEAP_TYPE_PIPELINE_STATISTICS1, D3D12_QUERY_TYPE_PIPELINE_STATISTICS1)
        } else {
            (D3D12_QUERY_HEAP_TYPE_PIPELINE_STATISTICS, D3D12_QUERY_TYPE_PIPELINE_STATISTICS)
        };
        let desc = D3D12_QUERY_HEAP_DESC { Type: ty, Count: 64, NodeMask: 0 };
        let mut heap = None;
        // SAFETY: a heap description and valid output storage on the current device.
        unsafe { device.CreateQueryHeap(&desc, &mut heap) }.ok()?;
        Some(Pool { heap: heap?, kind, free: AtomicU64::new(u64::MAX) })
    }).as_ref()?;
    let slot = reserve(&pool.free)?;
    // SAFETY: this list exclusively owns this index through its retirement.
    unsafe { list.BeginQuery(&pool.heap, pool.kind, slot) };
    Some(Sample { pool, slot, at, open: true })
}

// The last 64 gameplay windows of run 550 had at most a 2048-square
// viewport, so none could pass the previous size filter. Sample that
// bucket more sparsely, without advancing the larger bucket's sequence.
fn due(area: DepthStart, mid: &AtomicU64, large: &AtomicU64) -> bool {
    let (counter, period) = match area {
        DepthStart::UpTo2048Sq => (mid, 97),
        DepthStart::Larger => (large, 47),
        _ => return false,
    };
    counter.fetch_add(1, Ordering::Relaxed).is_multiple_of(period)
}

pub(super) fn sample(list: &ID3D12GraphicsCommandList, at: u32, area: DepthStart) -> Option<Sample> {
    static MID: AtomicU64 = AtomicU64::new(0);
    static LARGE: AtomicU64 = AtomicU64::new(0);
    if !due(area, &MID, &LARGE) { return None; }
    begin(list, at)
}

pub(super) fn finish(list: &ID3D12GraphicsCommandList, sample: &mut Option<Sample>) {
    if let Some(s) = sample.as_mut().filter(|s| s.open) {
        // SAFETY: same list and unique slot as the matching BeginQuery.
        unsafe { list.EndQuery(&s.pool.heap, s.pool.kind, s.slot) };
        s.open = false;
    }
}

impl Sample {
    pub(super) fn resolve(&self, list: &ID3D12GraphicsCommandList, stamps: &Stamps) {
        debug_assert!(!self.open);
        // SAFETY: ended query, 8-byte aligned after all timestamp slots, on
        // the full-size list's readback in COPY_DEST. Owner layers never sample.
        unsafe {
            list.ResolveQueryData(&self.pool.heap, self.pool.kind,
                self.slot, 1, &stamps.back, offset());
        }
    }
}

pub(super) fn mesh_counts(marks: &Marks, at: u32) -> Option<MeshStats> {
    let s = marks.sample.as_ref()?;
    if s.open || s.at != at || s.pool.kind != D3D12_QUERY_TYPE_PIPELINE_STATISTICS1 { return None; }
    let stamps = marks.stamps.as_ref()?;
    // SAFETY: called after landing the matching list. resolve placed one
    // stats1 result in the reserved tail of this list's live readback.
    Some(unsafe { stamps.at.byte_add(offset() as usize).cast::<MeshStats>().read_unaligned() })
}

#[derive(Default)]
pub(super) struct Detail {
    targets: HashMap<Target, Sum>,
    samples: Sum,
    vertices: u64,
    pixels: u64,
    primitives: u64,
    slowest: (u64, u64, u64),
    slowest_surface: Option<Target>,
}

impl Detail {
    pub(super) fn record(&mut self, start: DepthMark, ticks: u64, marks: &Marks, at: u32) {
        self.targets.entry(start.target).or_default().record(ticks);
        if marks.sample.as_ref().is_some_and(|s| s.at == at && !s.open && s.pool.kind == D3D12_QUERY_TYPE_PIPELINE_STATISTICS)
            && let Some(stamps) = &marks.stamps
        {
            // SAFETY: sum runs after the list's fence, while the readback
            // holding this resolved probe is still mapped and retained.
            let data = unsafe { stamps.at.byte_add(offset() as usize).cast::<Stats>().read_unaligned() };
            self.record_sample(start.target, ticks, &data);
        }
    }

    // An interval can set the sample peak on a surface other than the
    // one with most total ticks. Keep its counts and descriptor together.
    fn record_sample(&mut self, target: Target, ticks: u64, data: &Stats) {
        if self.samples.stretches == 0 || ticks > self.samples.longest {
            self.slowest = (data.IAPrimitives, data.VSInvocations, data.PSInvocations);
            self.slowest_surface = Some(target);
        }
        self.samples.record(ticks);
        self.vertices += data.VSInvocations;
        self.pixels += data.PSInvocations;
        self.primitives += data.IAPrimitives;
    }

    pub(super) fn report(&self, queue: usize, frames: f64, ms: &impl Fn(u64) -> f64, names: &HashMap<String, Sum>) {
        let tail = |name: &str| ms(names.get(name).map_or(0, |s| s.ticks)) / frames;
        let Some((target, cost)) = self.targets.iter().max_by_key(|(_, s)| s.ticks) else { return };
        tracing::info!(target: "larp_gpu::host", queue, frames, groups = self.targets.len(),
            surface = ?target, top_ms = ms(cost.ticks) / frames, barrier_ms = tail(BARRIER),
            clear_ms = tail(CLEAR), targets_ms = tail(TARGETS), samples = self.samples.stretches,
            sampled_ms = ms(self.samples.ticks), sampled_primitives = self.primitives,
            sampled_vs = self.vertices, sampled_ps = self.pixels, slowest_ms = ms(self.samples.longest),
            slowest_ia_vs_ps = ?self.slowest, slowest_surface = self.slowest_surface.as_ref().map(tracing::field::debug),
            "depth detail: heaviest surface and sampled work");
    }
}

#[cfg(test)]
pub(super) fn force_sample_for_test(list: &ID3D12GraphicsCommandList, zones: &OnList) {
    let mut m = zones.marks();
    if m.sample.is_none() {
        m.sample = begin(list, 0);
    }
}

#[cfg(test)]
pub(super) fn verify_rendered_probe(detail: &Detail) {
    assert_eq!(detail.samples.stretches, 1);
    assert!(detail.pixels > 0);
    eprintln!("Sampled {} pixel shader invocations in the synthetic draw", detail.pixels);
}

#[cfg(test)]
pub(super) fn verify_copy_probe(detail: &Detail, expected: u64) {
    assert_eq!(detail.samples.stretches, expected);
    assert_eq!((detail.vertices, detail.primitives, detail.pixels), (0, 0, 0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_probe_cadences_ignore_small_and_unknown_areas() {
        use DepthStart::*;
        let (mid, large) = (AtomicU64::new(0), AtomicU64::new(0));
        for i in 0..200 {
            for area in [Unknown, Empty, UpTo512Sq, UpTo1024Sq] {
                assert!(!due(area, &mid, &large));
            }
            assert_eq!(due(UpTo2048Sq, &mid, &large), i % 97 == 0);
            assert_eq!(due(Larger, &mid, &large), i % 47 == 0);
        }
        assert_eq!((mid.load(Ordering::Relaxed), large.load(Ordering::Relaxed)), (200, 200));
    }

    #[test]
    fn slowest_sample_keeps_its_surface_and_counts_while_totals_stay_pooled() {
        let mut detail = Detail::default();
        let a = Target { width: 4096, height: 16384, ..Default::default() };
        let b = Target { width: 2048, height: 8192, ..Default::default() };
        let stats = |n| Stats { IAPrimitives: n, VSInvocations: n * 2, PSInvocations: n * 3, ..Default::default() };
        assert_eq!(detail.slowest_surface, None);
        for (target, ticks, n) in [(a, 0, 1), (b, 7, 2), (a, 7, 3), (a, 4, 4)] {
            detail.targets.entry(target).or_default().record(ticks);
            detail.record_sample(target, ticks, &stats(n));
        }
        assert!(detail.targets[&a].ticks > detail.targets[&b].ticks);
        assert_eq!(detail.slowest_surface, Some(b));
        assert_eq!(detail.slowest, (2, 4, 6));
        assert_eq!((detail.samples.stretches, detail.samples.ticks, detail.samples.longest), (4, 18, 7));
        assert_eq!((detail.primitives, detail.vertices, detail.pixels), (10, 20, 30));
    }

    #[test]
    fn depth_stats_tail_is_disjoint_and_slots_exhaust_without_waiting() {
        let count = super::super::limit() as u32 + 2;
        assert_eq!(offset(), u64::from(count) * 8);
        assert_eq!(buffer_bytes(count), offset() + size_of::<MeshStats>() as u64);
        const { assert!(size_of::<MeshStats>() >= size_of::<Stats>()) };
        assert_eq!(buffer_bytes(3), 24);
        let free = AtomicU64::new(u64::MAX);
        for i in 0..64 { assert_eq!(reserve(&free), Some(i)); }
        assert_eq!(reserve(&free), None);
        free.fetch_or(1 << 37, Ordering::Relaxed);
        assert_eq!(reserve(&free), Some(37));
    }

    #[test]
    fn tracked_boundaries_stop_at_unrelated_work() {
        let zones = OnList::default();
        region(&zones, "draws", true);
        for name in [CLEAR, BARRIER, TARGETS] {
            region(&zones, name, false);
            assert_eq!(zones.depth_region.load(Ordering::Relaxed), 1);
        }
        region(&zones, "compute", false);
        region(&zones, CLEAR, false);
        assert_eq!(zones.depth_region.load(Ordering::Relaxed), 0);
    }
}
