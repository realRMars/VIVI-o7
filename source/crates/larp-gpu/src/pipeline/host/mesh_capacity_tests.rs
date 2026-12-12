//! The hardware test exercises the production recorder with synthetic
//! DXIL. Give it the four compiled fixtures through the test directory.

use super::*;
use std::{mem::ManuallyDrop, path::Path};
use windows::core::Interface;

const WIDTH: u32 = 64;
const HEIGHT: u32 = 16;
const IMAGE_BYTES: usize = (WIDTH * HEIGHT * 4) as usize;
const DRAW_CASES: u32 = 5;
const TIMESTAMP_OFFSET: usize = IMAGE_BYTES + 8 * DRAW_CASES as usize;

fn buffer_desc(bytes: u64) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    }
}

fn resource(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    desc: D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> ID3D12Resource {
    let heap = D3D12_HEAP_PROPERTIES { Type: heap, CreationNodeMask: 1, VisibleNodeMask: 1, ..Default::default() };
    let mut resource = None;
    // SAFETY: valid resource/heap descriptions for the host and an out pointer.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut resource) }.unwrap();
    resource.unwrap()
}

fn make_psos(
    gpu: &crate::host::Host,
    root: &ID3D12RootSignature,
    path: &Path,
) -> (ID3D12PipelineState, crate::mesh_capacity::Variants) {
    let mut state = GraphicsState::default();
    state.targets.NumRenderTargets = 1;
    state.targets.RTFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;
    state.depth.DepthEnable = false.into();
    state.rasterizer.CullMode = D3D12_CULL_MODE_NONE;
    let blend = &mut state.blend.RenderTarget[0];
    blend.BlendEnable = true.into();
    blend.SrcBlend = D3D12_BLEND_SRC_ALPHA;
    blend.DestBlend = D3D12_BLEND_INV_SRC_ALPHA;
    let pixel = std::fs::read(path.join("pixel.cso")).unwrap();
    let bytecode = |data: &[u8]| D3D12_SHADER_BYTECODE {
        pShaderBytecode: data.as_ptr().cast(),
        BytecodeLength: data.len(),
    };
    let make = |name, with_pixel| {
        let ms = std::fs::read(path.join(name)).unwrap();
        let ps = if with_pixel { bytecode(&pixel) } else { D3D12_SHADER_BYTECODE::default() };
        mesh_pipeline(&gpu.device, root, bytecode(&ms), ps, &state, u32::MAX, false, name).unwrap()
    };
    let normal = make("large.cso", true);
    let variants = crate::mesh_capacity::Variants {
        probe: make("probe.cso", false),
        small: make("small.cso", true),
        counter_param: 2,
    };
    (normal, variants)
}

#[test]
#[ignore = "uses synthetic DXIL fixtures and a hardware D3D12 adapter"]
fn ordered_mesh_capacity_executes_one_draw_and_preserves_blend_order() {
    let path = std::env::var_os("LARP_TEST_MESH_CAPACITY").expect("synthetic mesh fixtures");
    let gpu = crate::host::host().expect("a D3D12 host");
    assert!(gpu.mesh_shaders());
    let adapter = crate::host::wait_test_support::adapter_name(gpu);
    eprintln!("Adapter {adapter}");
    let root = crate::host::root_signature_from_params(&gpu.device, &[
        crate::host::root_param_constants(0, 1),
        crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
        crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
    ]).unwrap();
    let (normal, variants) = make_psos(gpu, &root, Path::new(&path));
    let frequency = gpu.queue_clock(crate::queues::GRAPHICS).expect("graphics clock").1;
    let render = |candidate, profile_groups: Option<u32>, wide_group| {
        let list = gpu.new_list().unwrap();
        let l = &list.list;
        let mesh = l.cast::<ID3D12GraphicsCommandList6>().unwrap();
        let target = resource(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(WIDTH),
            Height: HEIGHT,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        }, D3D12_RESOURCE_STATE_RENDER_TARGET);
        let readback = resource(&gpu.device, D3D12_HEAP_TYPE_READBACK, buffer_desc(TIMESTAMP_OFFSET as u64 + 16),
            D3D12_RESOURCE_STATE_COPY_DEST);
        // SAFETY: plain creation of one CPU-only RTV descriptor.
        let rtv: ID3D12DescriptorHeap = unsafe {
            gpu.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default()
            }).unwrap()
        };
        let mut queries: Option<ID3D12QueryHeap> = None;
        // SAFETY: the query description and result pointer are live.
        unsafe {
            gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC {
                Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0
            }, &mut queries).unwrap();
        }
        let queries = queries.unwrap();
        let groups = profile_groups.unwrap_or(crate::mesh_capacity::MIN_GROUPS);
        let (headers, counts) = list.upload(gpu, u64::from(groups) * 4 * u64::from(DRAW_CASES)).unwrap();
        // SAFETY: this fresh mapped upload range has capacity for all inputs.
        unsafe {
            let words = std::slice::from_raw_parts_mut(counts.cast::<u32>(),
                (DRAW_CASES * groups) as usize);
            words.fill(16 | (14 << 12));
            if profile_groups.is_none() {
                words[0] = 32 | (32 << 12);
                words[groups as usize + 125] = 112 | (14 << 12);
                words[2 * groups as usize + 23] = 16 | (112 << 12);
                words[3 * groups as usize + 11] |= 1 << 31;
            } else if wide_group {
                words[7] = 112 | (14 << 12);
            }
        }
        // SAFETY: all resources and pipeline objects outlive the recording and
        // the blocking queue submission below.
        unsafe {
            let handle = rtv.GetCPUDescriptorHandleForHeapStart();
            gpu.device.CreateRenderTargetView(&target, None, handle);
            l.OMSetRenderTargets(1, Some(&handle), false, None);
            l.ClearRenderTargetView(handle, &[0.0; 4], None);
            l.RSSetViewports(&[D3D12_VIEWPORT {
                Width: WIDTH as f32, Height: HEIGHT as f32, MaxDepth: 1.0, ..Default::default()
            }]);
            l.RSSetScissorRects(&[windows::Win32::Foundation::RECT {
                right: WIDTH as i32, bottom: HEIGHT as i32, ..Default::default()
            }]);
            l.SetGraphicsRootSignature(&root);
            l.SetPipelineState(&normal);
            l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            let draws = if profile_groups.is_none() { DRAW_CASES } else { 1 };
            for step in 0..draws {
                l.SetGraphicsRoot32BitConstant(0, step, 0);
                l.SetGraphicsRootShaderResourceView(1, headers.GetGPUVirtualAddress() + u64::from(step) * u64::from(groups) * 4);
                let count = if step == DRAW_CASES - 1 { 32 } else { groups };
                let used = candidate && crate::mesh_capacity::record(&list, &mesh, &variants, &normal, count);
                assert_eq!(used, candidate && count >= crate::mesh_capacity::MIN_GROUPS);
                if !used {
                    mesh.DispatchMesh(count, 1, 1);
                }
            }
            l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
            l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &readback, TIMESTAMP_OFFSET as u64);
            l.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 { Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: ManuallyDrop::new(Some(std::mem::transmute_copy(&target))),
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: D3D12_RESOURCE_STATE_RENDER_TARGET,
                    StateAfter: D3D12_RESOURCE_STATE_COPY_SOURCE,
                }) },
            }]);
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: ManuallyDrop::new(Some(std::mem::transmute_copy(&target))),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: ManuallyDrop::new(Some(std::mem::transmute_copy(&readback))),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: DXGI_FORMAT_R8G8B8A8_UNORM, Width: WIDTH, Height: HEIGHT, Depth: 1,
                        RowPitch: WIDTH * 4,
                    }
                }},
            };
            l.CopyTextureRegion(&to, 0, 0, 0, &from, None);
            if candidate && profile_groups.is_none() {
                let stride = crate::mesh_capacity::test_predicate_stride();
                let scratch = list.indirect_scratch(stride * u64::from(DRAW_CASES - 1)).unwrap();
                let sync = D3D12_GLOBAL_BARRIER {
                    SyncBefore: D3D12_BARRIER_SYNC_VERTEX_SHADING | D3D12_BARRIER_SYNC_EXECUTE_INDIRECT,
                    SyncAfter: D3D12_BARRIER_SYNC_COPY,
                    AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS | D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT,
                    AccessAfter: D3D12_BARRIER_ACCESS_COPY_SOURCE,
                };
                list.list7.Barrier(&[D3D12_BARRIER_GROUP {
                    Type: D3D12_BARRIER_TYPE_GLOBAL,
                    NumBarriers: 1,
                    Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &sync },
                }]);
                for i in 0..u64::from(DRAW_CASES - 1) {
                    l.CopyBufferRegion(&readback, IMAGE_BYTES as u64 + 8 * i, &scratch, stride * i, 8);
                }
            }
        }
        list.close();
        gpu.execute(&[&list]);
        let mut pixels = std::ptr::null_mut();
        // SAFETY: the GPU command list has finished copying exactly this region.
        unsafe {
            gpu.device.GetDeviceRemovedReason().unwrap();
            readback.Map(0, None, Some(&mut pixels)).unwrap();
            let image = std::slice::from_raw_parts(pixels.cast::<u8>(), IMAGE_BYTES).to_vec();
            if candidate && profile_groups.is_none() {
                let flags = std::slice::from_raw_parts(
                    pixels.cast::<u8>().add(IMAGE_BYTES).cast::<u64>(), (DRAW_CASES - 1) as usize);
                assert_eq!(flags, [0, 1, 1, 1], "either overflow or a skipped group keeps the 128-slot PSO");
            }
            let empty = D3D12_RANGE { Begin: 0, End: 0 };
            let ticks = std::slice::from_raw_parts(pixels.cast::<u8>().add(TIMESTAMP_OFFSET).cast::<u64>(), 2);
            let elapsed_us = (ticks[1] - ticks[0]) as f64 * 1e6 / frequency as f64;
            readback.Unmap(0, Some(&empty));
            (image, elapsed_us)
        }
    };
    let (before, _) = render(false, None, false);
    assert!(before.iter().any(|&byte| byte != 0), "must exercise rasterization and blending");
    assert_eq!(before, render(true, None, false).0);
    eprintln!("Identical blended output for the direct path, including boundary counts, both overflows, an unacknowledged group and a short draw");

    for (groups, wide_group) in [(128, false), (2048, false), (4095, false), (4096, false),
        (8192, false), (4096, true), (8192, true)] {
        let (pixels, _) = render(false, Some(groups), wide_group);
        let mut times = [Vec::new(), Vec::new()];
        for candidate in [true, false, false, true, true, false, false, true, true, false] {
            let (result, micros) = render(candidate, Some(groups), wide_group);
            assert_eq!(pixels, result);
            times[usize::from(candidate)].push(micros);
        }
        for sample in &mut times {
            sample.sort_by(f64::total_cmp);
        }
        let mix = if wide_group { "one wide group" } else { "all groups fit" };
        eprintln!("Direct draw {groups} groups ({mix}), normal {:.2} us, candidate {:.2} us", times[0][2], times[1][2]);
    }
}
