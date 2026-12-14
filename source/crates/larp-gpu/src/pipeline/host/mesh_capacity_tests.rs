//! The hardware test exercises the production recorder with synthetic
//! DXIL. Compile the fixture's mesh entry with CAP=128 and 32, and
//! with COUNTED=1 as large, small and counted.cso. Also compile probe
//! and pixel. Pass the directory in LARP_TEST_MESH_CAPACITY.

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
) -> (ID3D12PipelineState, ID3D12PipelineState, crate::mesh_capacity::Variants) {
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
        let check = mesh_probe_state(&state);
        mesh_pipeline(&gpu.device, root, bytecode(&ms), ps, if with_pixel { &state } else { &check },
            u32::MAX, false, name).unwrap()
    };
    let normal = make("large.cso", true);
    let variants = crate::mesh_capacity::Variants {
        probe: make("probe.cso", false),
        small: make("small.cso", true),
        counter_param: 2,
    };
    (normal, make("counted.cso", true), variants)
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
    let (normal, counted, variants) = make_psos(gpu, &root, Path::new(&path));
    let signature = crate::draw::host_signature(10, 12).unwrap();
    let frequency = gpu.queue_clock(crate::queues::GRAPHICS).expect("graphics clock").1;
    let render = |candidate: bool, profile_groups: Option<u32>, wide_group, indirect: bool| {
        let list = gpu.new_list().unwrap();
        let l = &list.list;
        // The reference draw has real raster work, unlike the copy-only
        // control in cardzones. Check the measured and unmeasured images
        // with the same equality assertions below.
        let measure = crate::cardzones::times() && profile_groups.is_none() && !candidate && !indirect;
        let family = crate::cardzones::times() && profile_groups.is_none() && indirect;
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
            let active = if indirect && candidate { &counted } else { &normal };
            l.SetPipelineState(active);
            if measure {
                crate::cardzones::mark_with_depth(&list, 0x81, || {
                    ("test draw".into(), Some(crate::cardzones::DepthStart::Larger.into()))
                });
            }
            if family { crate::cardzones::family_sample_for_test(&list, candidate); }
            l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            let draws = if profile_groups.is_none() { DRAW_CASES } else { 1 };
            for step in 0..draws {
                l.SetGraphicsRoot32BitConstant(0, step, 0);
                l.SetGraphicsRootShaderResourceView(1, headers.GetGPUVirtualAddress() + u64::from(step) * u64::from(groups) * 4);
                let count = if step == DRAW_CASES - 1 { 32 } else { groups };
                if indirect {
                    let (args, offset, _, data) = list.scratch_view(12).unwrap();
                    data.cast::<[u32; 3]>().write([count, 1, 1]);
                    l.ExecuteIndirect(signature.as_ref(), 1, &*args, offset, None, 0);
                    continue;
                }
                let used = candidate && crate::mesh_capacity::record(&list, &mesh, &variants, &normal, count);
                assert_eq!(used, candidate && count >= crate::mesh_capacity::MIN_GROUPS);
                if !used {
                    mesh.DispatchMesh(count, 1, 1);
                }
            }
            l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
            if family { crate::cardzones::own(&list, "family test end"); }
            if measure {
                crate::cardzones::depth_boundary(&list, crate::cardzones::DepthBoundary::Barrier);
            }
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
            if candidate && !indirect && profile_groups.is_none() {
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
        if family { crate::cardzones::verify_family_sample_for_test(&list, candidate); }
        if measure {
            crate::cardzones::verify_rendered_sample(&list);
        }
        let mut pixels = std::ptr::null_mut();
        // SAFETY: the GPU command list has finished copying exactly this region.
        unsafe {
            gpu.device.GetDeviceRemovedReason().unwrap();
            readback.Map(0, None, Some(&mut pixels)).unwrap();
            let image = std::slice::from_raw_parts(pixels.cast::<u8>(), IMAGE_BYTES).to_vec();
            if candidate && !indirect && profile_groups.is_none() {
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
    let (before, _) = render(false, None, false, false);
    assert!(before.iter().any(|&byte| byte != 0), "must exercise rasterization and blending");
    if std::env::var_os("VIVI_TEST_MASKED").is_some() {
        let mut visible = 0;
        for (i, pixel) in before.chunks_exact(4).enumerate() {
            if (i / WIDTH as usize + i % WIDTH as usize) & 1 == 0 {
                assert_eq!(pixel, [0; 4]);
            } else if pixel != [0; 4] {
                visible += 1;
            }
        }
        assert!(visible > 0);
        eprintln!("Checked masked coverage with {visible} visible pixels");
    }
    assert_eq!(before, render(true, None, false, false).0);
    assert_eq!(before, render(false, None, false, true).0);
    assert_eq!(before, render(true, None, false, true).0);
    eprintln!("Identical indirect output with shared vertex and primitive counts");
    eprintln!("Identical blended output for the direct path, including boundary counts, both overflows, an unacknowledged group and a short draw");

    for (groups, wide_group) in [(128, false), (2048, false), (4095, false), (4096, false),
        (8192, false), (4096, true), (8192, true)] {
        let (pixels, _) = render(false, Some(groups), wide_group, false);
        let mut times = [Vec::new(), Vec::new()];
        for candidate in [true, false, false, true, true, false, false, true, true, false] {
            let (result, micros) = render(candidate, Some(groups), wide_group, false);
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

/// Run this in its own process with a read-only local catalogue. The synthetic
/// test above exercises the recorder, but cannot catch a missing variant at
/// the production translation, root-signature or pipeline creation gates.
#[test]
#[ignore = "requires LARP_TEST_MESH_CATALOG, LARP_MESH_CAPACITY=1 and an NVIDIA D3D12 host"]
fn mesh_capacity_production_pipelines_from_local_catalogue() {
    use crate::pipeline::created::{GraphicsStates, ListedShaders, visit_listed};
    use std::collections::BTreeMap;
    let dir = std::path::PathBuf::from(std::env::var_os("LARP_TEST_MESH_CATALOG").unwrap());
    crate::shader_replace::open().expect("matching shader replacements");
    let gpu = host().expect("a D3D12 host");
    assert!(gpu.mesh_shaders() && larp_shader::emit::host_nvidia());
    let bytes = std::fs::read(dir.join("created-shaders.bin")).unwrap();
    let recipes = std::fs::read(dir.join("created-pipelines.bin")).unwrap();
    let (mut index, _) = ListedShaders::new(&bytes);
    let mut states = GraphicsStates::default();
    let mut counts = BTreeMap::<u64, [u32; 3]>::new();
    let mut counted = 0;
    let mut family = [0_u32; 3];
    visit_listed(&recipes, |record| {
        let Some(&(_, key)) = record.shaders().iter().find(|(stage, _)| *stage == "mesh") else { return };
        if !crate::mesh_capacity::wanted(&format!("{key:016x}")) { return; }
        let c = counts.entry(key).or_default();
        c[0] += 1;
        let Some(shaders) = record.shaders().iter().map(|&(stage, id)| index.resolve(stage, id)).collect::<Option<Vec<_>>>() else { return; };
        let mesh = shaders.iter().find(|s| s.stage == "mesh").unwrap();
        if c[1] == 0 {
            let normal = mesh.translated().expect("translation");
            let programs = mesh.mesh_capacity().expect("eligibility and binding checks");
            if programs.counted.is_none() {
                let reason = larp_shader::emit::translate_mesh_counted(&mesh.container).err();
                eprintln!("fixed fallback {key:016x} {reason:?}");
            }
            let mut validator = larp_shader::emit::validator::Validator::load(
                larp_shader::emit::validator::Validator::default_path().as_deref()).unwrap();
            let only = crate::mesh_capacity::counted_only(&mesh.hash);
            assert_eq!(programs.variants.is_none(), only);
            if only { assert!(programs.counted.is_some()); }
            for t in programs.variants.iter().flat_map(|(probe, small)| [probe, small]).chain(programs.counted.as_ref()) {
                validator.validate(&mut t.dxil.clone()).unwrap();
            }
            eprintln!("{key:016x} replaced={} stores={} image_stores={} root_uavs={} variants={}",
                normal.replaced, normal.stores, normal.stores_images, normal.host.root_uavs.len(), programs.variants.is_some());
        }
        let (graphics, _) = record.graphics_cached(&mut states);
        if let Some(p) = HostPipeline::new(&shaders, graphics.as_deref(), false) {
            c[1] += 1;
            assert_eq!(p.counted_mesh, mesh.mesh_capacity().unwrap().counted.is_some());
            counted += usize::from(p.counted_mesh);
            c[2] += u32::from(p.mesh_capacity.is_some());
            if shaders.iter().any(|s| s.stage == "pixel" &&
                crate::mesh_capacity::family_pair(&mesh.hash, &s.hash)) {
                let g = graphics.as_deref().unwrap();
                assert!(p.counted_mesh && p.mesh_capacity.is_none());
                assert_eq!(p.stages.len(), 2);
                assert!(!p.stages[0].quad && !p.stages[1].quad);
                let six = g.targets.NumRenderTargets == 6;
                assert_eq!(p.family_label, if six { " [vivi:6:plain:counted]" }
                    else { " [vivi:1:plain:counted]" });
                family[usize::from(six)] += 1;
                if six && g.takes_quad_mask() {
                    let masked = HostPipeline::new(&shaders, Some(g), true).expect("masked family");
                    assert_eq!(masked.family_label, " [vivi:6:quad:counted]");
                    assert!(masked.counted_mesh && masked.mesh_capacity.is_none());
                    assert!(!masked.stages[0].quad && masked.stages[1].quad);
                    assert_ne!(masked.stages[1].translated().host.dxil, p.stages[1].translated().host.dxil);
                    assert_eq!(masked.sample_mask, p.sample_mask);
                    family[2] += 1;
                }
            } else {
                assert!(p.family_label.is_empty());
            }
        }
    });
    eprintln!("catalogue counts [recipes, built, with variants]: {counts:?}");
    eprintln!("hot family pipelines [one, six, masked six]: {family:?}");
    assert!(family.iter().all(|&n| n > 0));
    assert_eq!(counts.len(), 10);
    eprintln!("counted primary PSOs: {counted}");
    assert!(counted > 0);
    let mut new_psos = 0;
    for (&key, &[recipes, built, variants]) in &counts {
        assert!(built > 0 && recipes == built);
        if crate::mesh_capacity::counted_only(&format!("{key:016x}")) {
            assert_eq!(variants, 0);
            new_psos += built;
        } else {
            assert_eq!(variants, built);
        }
    }
    assert!(new_psos > 0);
    assert_eq!(new_psos as usize, counted, "all counted pipelines in this catalogue should omit the probe");
    eprintln!("counted without probe or additional UAV: {new_psos}");
}

#[test]
#[ignore = "needs local pipeline catalogue and LARP_CARD_TIMES=1 on D3D12"]
fn depth_work_matches_cached_inputless_depth_pipelines() {
    use crate::pipeline::created::{GraphicsStates, ListedShaders, visit_listed};
    let dir = std::path::PathBuf::from(std::env::var_os("LARP_TEST_MESH_CATALOG").unwrap());
    crate::shader_replace::open().expect("matching shader replacements");
    let _host = host().expect("D3D12 host");
    let bytes = std::fs::read(dir.join("created-shaders.bin")).unwrap();
    let recipes = std::fs::read(dir.join("created-pipelines.bin")).unwrap();
    let (mut index, _) = ListedShaders::new(&bytes);
    let mut states = GraphicsStates::default();
    let mut n = 0;
    visit_listed(&recipes, |record| {
        let shaders = record.shaders();
        if !shaders.iter().any(|&(_,k)| k == 0x5d627391703fcb4c)
            || !shaders.iter().any(|&(_,k)| k == 0x4a399c417a239bc8) { return; }
        let shaders: Vec<_> = shaders.iter().map(|&(stage,k)| index.resolve(stage,k).unwrap()).collect();
        let (g, _) = record.graphics_cached(&mut states);
        let g = g.unwrap();
        let p = HostPipeline::new(&shaders, Some(&g), false).unwrap();
        assert!(p.trace_depth_work && g.depth.DepthEnable.as_bool());
        assert_eq!((p.slots, g.targets.NumRenderTargets), (0,0));
        assert!(p.stages.iter().any(|stage| stage.shader.stage == "pixel"));
        if n == 0 {
            let mut validator = larp_shader::emit::validator::Validator::load(
                larp_shader::emit::validator::Validator::default_path().as_deref()).unwrap();
            for shader in &shaders {
                let stage = shader.translated().expect("fresh translation");
                validator.validate(&mut stage.host.dxil.clone()).unwrap();
                eprintln!("depth {} validated {} bytes replaced={}", shader.stage, stage.host.dxil.len(), stage.replaced);
            }
        }
        n += 1;
    });
    assert!(n > 0);
    eprintln!("{n} depth pipelines retained the pixel stage and no vertex input");
}

/// Compare two versions of each synthetic pixel shader on the same surface.
/// One submission holds a pair. Only the draw lies between its timestamps,
/// and both images are checked even for the discarded warm-up pair.
#[test]
#[ignore = "requires LARP_TEST_HALF_RASTER and native NVIDIA D3D12"]
fn half_raster_comparison() {
    const SIDE: u32 = 2048;
    const PAIRS: usize = 9;
    let dir = std::path::PathBuf::from(std::env::var_os("LARP_TEST_HALF_RASTER").expect("raster fixtures"));
    assert!(!crate::host::on_wine(), "requires native Windows");
    let gpu = host().expect("D3D12 host");
    assert!(gpu.is_discrete_nvidia(), "requires a discrete NVIDIA adapter");
    let hz = gpu.queue_clock(crate::queues::GRAPHICS).expect("graphics clock").1;
    assert!(hz > 0);
    eprintln!("Adapter {}, graphics clock {hz} Hz", crate::host::wait_test_support::adapter_name(gpu));
    let root = crate::host::root_signature_from_params(&gpu.device, &[]).unwrap();
    let vertex = std::fs::read(dir.join("tri.cso")).unwrap();
    let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE {
        pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len(),
    };
    let mut queries: Option<ID3D12QueryHeap> = None;
    // SAFETY: four timestamp slots, reused only after the previous pair has landed.
    unsafe {
        gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC {
            Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 4, NodeMask: 0,
        }, &mut queries).unwrap();
    }
    let queries = queries.unwrap();
    assert!(crate::cardzones::times(), "set LARP_CARD_TIMES=1 for the draw marker comparison");
    for (case, depth) in [("edge", false), ("depth", true), ("markers", false)] {
        let mut state = GraphicsState::default();
        state.rasterizer.CullMode = D3D12_CULL_MODE_NONE;
        state.depth.DepthEnable = depth.into();
        state.depth.DepthFunc = D3D12_COMPARISON_FUNC_LESS;
        let (format, flags, writing, stride) = if depth {
            state.depth_format = DXGI_FORMAT_D16_UNORM;
            (state.depth_format, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_STATE_DEPTH_WRITE, 2)
        } else {
            state.targets.NumRenderTargets = 1;
            state.targets.RTFormats[0] = DXGI_FORMAT_R32_UINT;
            (DXGI_FORMAT_R32_UINT, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_STATE_RENDER_TARGET, 4)
        };
        let pipelines = ["old", "new"].map(|version| {
            let variant = if case == "markers" { "edge" } else { case };
            let pixel = std::fs::read(dir.join(format!("{version}-{variant}.cso"))).unwrap();
            // SAFETY: the descriptor borrows the root and both bytecode slices through creation.
            unsafe {
                gpu.device.CreateGraphicsPipelineState::<ID3D12PipelineState>(&D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    VS: code(&vertex), PS: code(&pixel), BlendState: state.blend,
                    SampleMask: state.sample_mask, RasterizerState: state.rasterizer,
                    DepthStencilState: state.depth, PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                    NumRenderTargets: state.targets.NumRenderTargets, RTVFormats: state.targets.RTFormats,
                    DSVFormat: state.depth_format, SampleDesc: state.samples, ..Default::default()
                }).unwrap()
            }
        });
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Format: format, Width: u64::from(SIDE), Height: SIDE,
            DepthOrArraySize: 1, MipLevels: 1, SampleDesc: state.samples, Flags: flags, ..Default::default()
        };
        let target = resource(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, desc, writing);
        let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut size = 0;
        // SAFETY: outputs for the single subresource, including the device's depth copy format.
        unsafe {
            gpu.device.GetCopyableFootprints(&desc, 0, 1, 0, Some(&mut footprint), None, None, Some(&mut size));
        }
        assert_eq!(footprint.Offset, 0);
        assert_eq!(footprint.Footprint.RowPitch, SIDE * stride);
        assert_eq!(size, u64::from(SIDE * SIDE * stride));
        let buffers = [(); 2].map(|()| resource(&gpu.device, D3D12_HEAP_TYPE_READBACK,
            buffer_desc(size + 16), D3D12_RESOURCE_STATE_COPY_DEST));
        let mut times = [[0_u64; PAIRS]; 2];
        let mut cpu = [[0_u64; PAIRS]; 2];
        let recorded = [super::RecordedOn::default(), super::RecordedOn::default()];
        let mut wins = 0;
        let mut ties = 0;
        for pair in 0..=PAIRS {
            let list = gpu.new_list().unwrap();
            let l = &list.list;
            let first = pair % 2;
            for index in [first, 1 - first] {
                let slot = index as u32 * 2;
                let buffer = &buffers[index];
                // SAFETY: live typed views and pipelines, one full subresource per buffer.
                // Both referenced resources and the query heap outlive submission.
                unsafe {
                    if depth {
                        let dsv = gpu.dsv(&target, None);
                        l.OMSetRenderTargets(0, None, false, Some(&dsv));
                        l.ClearDepthStencilView(dsv, D3D12_CLEAR_FLAG_DEPTH, 1.0, 0, None);
                    } else {
                        let rtv = gpu.rtv(0, Some(&target), None);
                        l.OMSetRenderTargets(1, Some(&rtv), false, None);
                        l.ClearRenderTargetView(rtv, &[0.0; 4], None);
                    }
                    l.RSSetViewports(&[D3D12_VIEWPORT {
                        Width: SIDE as f32, Height: SIDE as f32, MaxDepth: 1.0, ..Default::default()
                    }]);
                    l.RSSetScissorRects(&[windows::Win32::Foundation::RECT {
                        right: SIDE as i32, bottom: SIDE as i32, ..Default::default()
                    }]);
                    l.SetGraphicsRootSignature(&root);
                    l.SetPipelineState(&pipelines[index]);
                    l.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                    l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, slot);
                    let started = std::time::Instant::now();
                    if case == "markers" {
                        // Both sides bind the same two real PSOs 2,048 times.
                        // A uses 552 grouping and bookkeeping. B uses the list
                        // hint and 553 markers. Force a sampled warmup before
                        // measuring with the actual sparse selection rule.
                        let mut holds = 0;
                        for tile in 0..2048 {
                            let left = (tile % 32) * 64;
                            let top = (tile / 32) * 32;
                            l.RSSetScissorRects(&[windows::Win32::Foundation::RECT {
                                left, top, right: left + 64, bottom: top + 32,
                            }]);
                            let bind = &pipelines[(tile % 2) as usize];
                            let name = if tile % 2 == 0 { "draws: mesh a + pixel x" } else { "draws: vertex b + pixel y" };
                            if index == 0 {
                                crate::cardzones::own(&list, "draws: other graphics (grouped)");
                            } else if pair == 0 {
                                crate::cardzones::sample_for_test(&list, bind.as_raw() as u64, name);
                            } else {
                                crate::cardzones::mark_pipeline(&list, bind.as_raw() as u64, true, || (name.into(), None));
                            }
                            l.SetPipelineState(bind);
                            let mut keep = || {
                                list.used_pipeline(name);
                                list.keep_pipeline(bind, &root);
                                holds += 1;
                            };
                            if index == 0 { keep(); } else { recorded[(tile % 2) as usize].once(&list, keep); }
                            l.DrawInstanced(3, 1, 0, 0);
                        }
                        assert_eq!(holds, if index == 0 { 2048 } else { 2 });
                        crate::cardzones::own(&list, "raster comparison complete");
                    } else {
                        l.DrawInstanced(3, 1, 0, 0);
                    }
                    if pair > 0 { cpu[index][pair - 1] = started.elapsed().as_nanos() as u64; }
                    l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, slot + 1);
                    l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, slot, 2, buffer, size);
                    l.ResourceBarrier(&[crate::host::transition(&target, writing, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                    let to = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(buffer), Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
                    };
                    let from = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(&target), Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                    };
                    l.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                    l.ResourceBarrier(&[crate::host::transition(&target, D3D12_RESOURCE_STATE_COPY_SOURCE, writing)]);
                }
            }
            list.close();
            gpu.execute(&[&list]);
            if case == "markers" && pair == 0 {
                crate::cardzones::verify_ordinary_sample_for_test(&list);
            }
            // SAFETY: execute waits for both full copies and their two aligned u64 timestamps.
            // No reference into the readback buffers survives Unmap.
            let elapsed = unsafe {
                gpu.device.GetDeviceRemovedReason().unwrap();
                let mut images: [&[u8]; 2] = [&[]; 2];
                let mut elapsed = [0; 2];
                for (i, buffer) in buffers.iter().enumerate() {
                    let mut ptr = std::ptr::null_mut();
                    buffer.Map(0, None, Some(&mut ptr)).unwrap();
                    images[i] = std::slice::from_raw_parts(ptr.cast::<u8>(), size as usize);
                    let ticks = ptr.cast::<u8>().add(size as usize).cast::<[u64; 2]>().read();
                    assert!(ticks[1] > ticks[0], "{case} invalid timestamps {ticks:?}");
                    elapsed[i] = ticks[1] - ticks[0];
                }
                let texel = stride as usize;
                assert!(images[0].chunks_exact(texel).any(|p| p != &images[0][..texel]), "{case} uniform output");
                if images[0] != images[1] {
                    let at = images[0].iter().zip(images[1]).position(|(a, b)| a != b).unwrap() / texel;
                    panic!("{case} pair {pair} differs at texel {at}");
                }
                for buffer in &buffers {
                    buffer.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
                }
                elapsed
            };
            if pair != 0 {
                times[0][pair - 1] = elapsed[0];
                times[1][pair - 1] = elapsed[1];
                wins += usize::from(elapsed[1] < elapsed[0]);
                ties += usize::from(elapsed[1] == elapsed[0]);
            }
        }
        let [old, new] = times.map(|mut ticks| {
            ticks.sort_unstable();
            ticks[PAIRS / 2] as f64 * 1e6 / hz as f64
        });
        if case == "markers" {
            let ns = cpu.map(|mut v| {v.sort_unstable(); v[PAIRS/2]});
            eprintln!("CPU marker and retention comparison, 552 {} ns, 553 {} ns, holds 2048 to 2", ns[0], ns[1]);
        }
        eprintln!("{case} {SIDE}x{SIDE} bit-identical non-uniform output, median old {old:.3} us, new {new:.3} us, new wins {wins}/{PAIRS}, ties {ties}");
    }
}

/// tri.cso covers the viewport. six.cso writes the one-based pixel number
/// plus 1024 times the output slot. Shuffle resources to catch view mixups.
#[test]
#[ignore = "requires LARP_TEST_HALF_RASTER with tri.cso and six.cso on native NVIDIA D3D12"]
fn half_raster_six_target_order() {
    let dir = std::path::PathBuf::from(std::env::var_os("LARP_TEST_HALF_RASTER").expect("raster fixtures"));
    let gpu = host().expect("native D3D12 host");
    assert!(!crate::host::on_wine() && gpu.is_discrete_nvidia());
    let root = crate::host::root_signature_from_params(&gpu.device, &[]).unwrap();
    let [vs, ps] = ["tri.cso", "six.cso"].map(|file| std::fs::read(dir.join(file)).unwrap());
    let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() };
    let mut state = GraphicsState::default();
    state.rasterizer.CullMode = D3D12_CULL_MODE_NONE;
    state.depth.DepthEnable = false.into();
    state.targets.RTFormats[..6].fill(DXGI_FORMAT_R32_UINT);
    // SAFETY: all borrowed shader bytecode and the root live through creation.
    let pso = unsafe {
        gpu.device.CreateGraphicsPipelineState::<ID3D12PipelineState>(&D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root), VS: code(&vs), PS: code(&ps),
            BlendState: state.blend, SampleMask: state.sample_mask, RasterizerState: state.rasterizer,
            DepthStencilState: state.depth, PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 6, RTVFormats: state.targets.RTFormats, SampleDesc: state.samples, ..Default::default()
        }).unwrap()
    };
    let writing = D3D12_RESOURCE_STATE_RENDER_TARGET;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Format: DXGI_FORMAT_R32_UINT, Width: u64::from(WIDTH),
        Height: HEIGHT, DepthOrArraySize: 1, MipLevels: 1, SampleDesc: state.samples,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, ..Default::default()
    };
    let targets = [(); 6].map(|()| resource(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, desc, writing));
    let readback = resource(&gpu.device, D3D12_HEAP_TYPE_READBACK,
        buffer_desc((12 * IMAGE_BYTES) as u64), D3D12_RESOURCE_STATE_COPY_DEST);
    let list = gpu.new_list().unwrap();
    let l = &list.list;
    let order = [4, 2, 5, 0, 3, 1];
    // SAFETY: the six TLS slots are contiguous and live until recording.
    // 64 R32 texels give a 256-byte pitch and each image occupies 4096 bytes.
    // All targets and the readback allocation outlive the command list.
    unsafe {
        let stride = gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize;
        l.SetGraphicsRootSignature(&root);
        l.SetPipelineState(&pso);
        l.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        l.RSSetViewports(&[D3D12_VIEWPORT { Width: WIDTH as f32, Height: HEIGHT as f32, MaxDepth: 1.0, ..Default::default() }]);
        l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { right: WIDTH as i32, bottom: HEIGHT as i32, ..Default::default() }]);
        for (pass, range) in [false, true].into_iter().enumerate() {
            let handles = std::array::from_fn::<_, 6, _>(|i| gpu.rtv(i as u32, Some(&targets[order[i]]), None));
            assert!(handles.windows(2).all(|pair| pair[1].ptr == pair[0].ptr + stride));
            for h in handles { l.ClearRenderTargetView(h, &[0.0; 4], None); }
            l.OMSetRenderTargets(6, Some(handles.as_ptr()), range, None);
            l.DrawInstanced(3, 1, 0, 0);
            l.OMSetRenderTargets(0, None, false, None);
            for (i, target) in targets.iter().enumerate() {
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&readback), Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: ((pass * 6 + i) * IMAGE_BYTES) as u64,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: desc.Format, Width: WIDTH, Height: HEIGHT, Depth: 1, RowPitch: WIDTH * 4 },
                    } },
                };
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(target), Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                l.ResourceBarrier(&[crate::host::transition(target, writing, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                l.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                l.ResourceBarrier(&[crate::host::transition(target, D3D12_RESOURCE_STATE_COPY_SOURCE, writing)]);
            }
        }
    }
    list.close();
    gpu.execute(&[&list]);
    // SAFETY: execute waited for all 12 copies. Copy mapped data before unmapping.
    let words = unsafe {
        gpu.device.GetDeviceRemovedReason().unwrap();
        let mut ptr = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut ptr)).unwrap();
        let words = std::slice::from_raw_parts(ptr.cast::<u32>(), 12 * IMAGE_BYTES / 4).to_vec();
        readback.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
        words
    };
    let (array, range) = words.split_at(words.len() / 2);
    assert!(array == range, "six-target array and contiguous bindings differ");
    for (slot, index) in order.into_iter().enumerate() {
        for pixel in 0..1024 {
            assert_eq!(range[index * 1024 + pixel], (1 + pixel + 1024 * slot) as u32, "output {slot}, pixel {pixel}");
        }
    }
    eprintln!("Six shuffled R32 outputs identical across binding modes, all 6144 pixels matched their expected slot and position");
}

#[test]
#[ignore = "requires NVIDIA and the matched local catalogue"]
fn compute_contract_catalogue() {
    use crate::pipeline::created::{GraphicsStates, ListedShaders, visit_listed};
    use nomesh_screen::emit as nm;
    let dir=std::path::PathBuf::from(std::env::var_os("LARP_TEST_MESH_CATALOG").unwrap());
    crate::shader_replace::open().unwrap();
    assert!(host().unwrap().mesh_shaders());
    nm::set_host_nvidia(true);
    nm::set_host_wave_range(32,32);
    nm::set_mesh_emulation(true);
    nm::set_view_heap_limit(larp_shader::emit::view_heap_limit());
    nm::set_view_title_limit(larp_shader::emit::view_title_limit());
    let bytes = std::fs::read(dir.join("created-shaders.bin")).unwrap();
    let recipes = std::fs::read(dir.join("created-pipelines.bin")).unwrap();
    let (mut index, _) = ListedShaders::new(&bytes);
    let mut pairs = std::collections::BTreeSet::new();
    let mut states = GraphicsStates::default();
    visit_listed(&recipes, |record| {
        let Some(&(_,id))=record.shaders().iter().find(|(s,_)|*s=="mesh") else {return};
        let Some(&(_,ps))=record.shaders().iter().find(|(s,_)|*s=="pixel") else {return};
        if !matches!(id,0x674e860f9713b8ce | 0xdbbc6ccc56963935) {return;}
        let mesh=index.resolve("mesh",id).unwrap();
        let n=mesh.translated().unwrap();
        let h=&n.host;
        let (gs,_)=record.graphics_cached(&mut states);
        let g=gs.as_ref().unwrap();
        let targets=g.targets.NumRenderTargets;
        if !pairs.insert((id,ps,targets)) {return;}
        eprintln!("variant {id:x} {ps:x} rt={targets}");
        let pixel=index.resolve("pixel",ps).unwrap();
        let plan=HostPipeline::new(&[mesh.clone(),pixel],Some(g),false).expect("native");
        eprintln!("contract {id:x} actual={} stores_by_addr={} samples={} hash={}",plan.hybrid.is_some(),n.stores_by_address,g.samples.Count,mesh.hash);
        let expected=targets==6 && ps==0x3b8e20bfbc47af72;
        if !expected {
            assert!(plan.hybrid.is_none());
            return;
        }
        assert!(plan.counted_mesh);
        assert_eq!(plan.hybrid.as_ref().expect("costly pair").family.groups(),
            if id==0x674e860f9713b8ce {740} else {307});
        eprintln!("path {id:x} hybrid={} counted={}",plan.hybrid.is_some(),plan.counted_mesh);
        let f=nm::translate(&mesh.container).expect("CS");
        let emu=f.mesh_emu.as_ref().unwrap();
        macro_rules! eq { ($a:ident)=>{format!("{:?}",h.$a)==format!("{:?}",f.$a)} }
        eprintln!("pair {id:016x} {ps:016x} RT={} flags={:?} group={} gid={} cbvs={} srvs={} uavs={} uf={} data={} smp={} static={} indexed={} half={} reads={} slots={} extras={} words={}/{}",
        g.targets.NumRenderTargets,[g.depth_bounds,n.replaced,n.stores,n.stores_images],emu.group_bytes(),emu.reads_group_id,eq!(root_cbvs),eq!(root_srvs),eq!(root_uavs),h.root_uavs.len(),eq!(user_data),eq!(samplers),eq!(static_samplers),eq!(root_indexed_views),eq!(half_views),eq!(constant_reads),eq!(slot_views),h.direct_constants.len(),h.user_data_dwords(),f.user_data_dwords());
    });
    assert!(crate::draw::hybrid::router().is_some());
    assert_eq!(pairs.iter().filter(|(_,_,n)|*n==6).count(),16);
    for id in [0x674e860f9713b8ce,0xdbbc6ccc56963935] {
        assert!(pairs.contains(&(id,0x3b8e20bfbc47af72,6)));
    }
}
