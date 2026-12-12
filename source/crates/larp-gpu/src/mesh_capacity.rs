//! A large direct mesh draw may use the small output declaration if every
//! group acknowledges that its allocation fits. The probe writes only
//! list-owned scratch. Both predicated variants use the original dispatch
//! dimensions, root data and targets in the original draw's place.

use std::{mem::ManuallyDrop, sync::{Once, OnceLock}};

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
    }) && matches!(hash,
        "45f081396c2c59ba" | "674e860f9713b8ce" | "dbbc6ccc56963935" | "a6a6702e5c2a8ba9"
        | "df4b2c7798c14c90" | "adc5c689b0552cc2" | "0a2ea81ca59d6510" | "29f7805ffefc2e63"
    )
}

/// The amortisation floor measured on the RTX 3070. Use the direct call's
/// dimensions to reject small draws before recording any GPU commands.
pub(crate) const MIN_GROUPS: u32 = 4096;
const SEED_OFFSET: u64 = 16;
const ALLOCATION: u64 = 32;
const INDIRECT: D3D12_BARRIER_SYNC = D3D12_BARRIER_SYNC_EXECUTE_INDIRECT;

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
        l.ExecuteIndirect(&signature, 1, &*args, offset, None, 0);
        l.SetPredication(&scratch, at, D3D12_PREDICATION_OP_EQUAL_ZERO);
        l.SetPipelineState(normal);
        l.ExecuteIndirect(&signature, 1, &*args, offset, None, 0);
        l.SetPredication(None, 0, D3D12_PREDICATION_OP_EQUAL_ZERO);
    }
    static FIRST_PROBE: Once = Once::new();
    FIRST_PROBE.call_once(|| tracing::info!(target: "larp_gpu::host", groups,
        "mesh capacity: recorded a direct-draw probe"));
    true
}

fn scratch_barrier(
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
