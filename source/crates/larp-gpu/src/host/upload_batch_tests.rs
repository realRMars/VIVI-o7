use super::*;

#[test]
fn removed_fence_is_never_a_completed_dependency() {
    for observed in [0, 1, 2, 1024, u64::MAX - 1] {
        assert_eq!(dependency_progress(observed), Some(observed));
    }
    assert_eq!(dependency_progress(u64::MAX), None);
}

#[test]
#[ignore = "native D3D12 device and isolated pieces and submission state"]
fn geometry_reuse_waits_for_retirement_and_preserves_every_byte() {
    let gpu = host().expect("native D3D12 host");
    eprintln!("Adapter {}", wait_test_support::adapter_name(gpu));
    let _guard = gpu.submitted.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(finished(), 0);
    const SIZE: usize = 32 << 20;
    let read = gpu.read_back_buffer(Pool::ReadBack, SIZE as u64).unwrap();
    let mut expected = vec![0u8; SIZE];
    let mut pinned = Vec::new();
    for number in 1..=6u64 {
        for (i, byte) in expected.iter_mut().enumerate() {
            *byte = (i.wrapping_mul(53) ^ (i >> 16) ^ (number as usize * 37)) as u8;
        }
        let batch = crate::pieces::test_geometry_batch(&read, &expected, number);
        assert_eq!(batch.len(), 4);
        let source = &batch[0].from;
        assert!(batch.iter().all(|c| c.from.as_raw() == source.as_raw()));
        if number <= 2 {
            pinned.push(source.clone());
            if number == 2 {
                assert_ne!(pinned[0].as_raw(), pinned[1].as_raw());
            }
        } else {
            assert_eq!(source.as_raw(), pinned[(number as usize - 1) % 2].as_raw());
        }
        let target = gpu.copy_sent.load(Ordering::Acquire) + 1;
        gpu.copy_send(number, &batch);
        gpu.signal_copies();
        assert_eq!(gpu.copy_sent.load(Ordering::Acquire), target);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        // SAFETY: the device and both resources stay alive through completion.
        while unsafe { gpu.copy_fence.GetCompletedValue() } != target {
            assert!(std::time::Instant::now() < until, "geometry copy did not land");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // SAFETY: all four disjoint writes landed and the destination has SIZE bytes.
        let mismatch = unsafe {
            let mut data = std::ptr::null_mut();
            read.Map(0, None, Some(&mut data)).unwrap();
            let data = std::slice::from_raw_parts(data.cast::<u8>(), SIZE);
            let mismatch = data.iter().zip(&expected).position(|(a, b)| a != b);
            read.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
            mismatch
        };
        assert_eq!(mismatch, None, "wrong contents on turn {number}");
        // Leave the newest submission unpublished: only the older buffer
        // may be reused, even though both copies physically completed here.
        FINISHED.store(number - 1, Ordering::SeqCst);
    }
    FINISHED.store(6, Ordering::SeqCst);
    eprintln!("{} bytes verified, 2 distinct arenas, 4 safe reuses", 6 * SIZE);
}

#[test]
#[ignore = "native D3D12 copy, graphics and compute queues in an isolated process"]
fn consumers_cannot_overtake_an_early_copy_signal() {
    use std::time::{Duration, Instant};
    use crate::queues::{COMPUTE, GRAPHICS};
    use super::wait_test_support::QueueGate;
    let gpu = host().expect("native D3D12 host");
    eprintln!("Adapter {}", wait_test_support::adapter_name(gpu));
    let _guard = gpu.submitted.lock().unwrap_or_else(|e| e.into_inner());
    assert!(crate::perf_flags::opt_copy_batch());
    let markers: [ID3D12Fence; 2] = std::array::from_fn(|_| {
        // SAFETY: private completion markers on the test device.
        unsafe { gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap()
    });
    const N: usize = 375;
    const SIZE: usize = N * 64;
    let (upload, mapped) = gpu.upload_buffer(Pool::Upload, SIZE as u64).unwrap();
    let read = gpu.read_back_buffer(Pool::ReadBack, SIZE as u64).unwrap();
    let done = |f: &ID3D12Fence| {
        // SAFETY: all queues and fences stay alive throughout the test.
        dependency_progress(unsafe { f.GetCompletedValue() }).expect("device lost")
    };
    for turn in 1u64..=64 {
        let early = turn % 2 == 1;
        let hold_mapping = (turn - 1) % 4 >= 2;
        let bytes: Vec<u8> = (0..SIZE).map(|i| ((i / 64) ^ i ^ turn as usize) as u8).collect();
        // SAFETY: the previous iteration waited for both consumers. The mapped
        // upload is private and the readback has the same byte capacity.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), mapped, SIZE) };
        let mut refs: Vec<CopyRef<'_>> = (0..N).map(|i| {
            let at = (i * 47 % N * 64) as u64;
            CopyRef { class: CopyClass::Pieces, from: &upload, offset: at, to: &read, at, len: 64 }
        }).collect();
        let mut expected = bytes.clone();
        if (turn - 1) % 8 >= 4 {
            refs.push(CopyRef { class: CopyClass::Pieces, from: &upload, offset: 128, to: &read, at: 32, len: 64 });
            expected[32..96].copy_from_slice(&bytes[128..192]);
        }
        let timeout = Duration::from_secs(3);
        let gate = if hold_mapping {
            let gate = QueueGate::new(gpu, GRAPHICS, timeout);
            gpu.geometry_tiles_sent();
            gpu.copies_behind_tiles();
            gate
        } else {
            QueueGate::hold(gpu, &gpu.copy_queue, timeout)
        };
        let target = gpu.copy_sent.load(Ordering::Acquire) + 1;
        if early {
            gpu.send_upload_batch(turn, &refs);
        } else {
            // Control: enqueue the same signal only after descriptor cleanup.
            gpu.copy_send_refs(turn, &refs);
        }
        drop(refs);
        gpu.signal_copies();
        assert_eq!(gpu.copy_sent.load(Ordering::Acquire), target);
        for queue in [GRAPHICS, COMPUTE] {
            gpu.behind_copies(queue);
            gpu.behind_copies(queue);
            // SAFETY: one test marker per consuming queue, after its wait.
            unsafe { gpu.queues[queue].Signal(&markers[queue], turn) }.unwrap();
        }
        std::thread::sleep(Duration::from_millis(2));
        assert!(gate.is_closed());
        assert!(done(&gpu.copy_fence) < target);
        for marker in &markers {
            assert_eq!(done(marker), turn - 1, "consumer passed blocked upload on turn {turn}");
        }
        drop(gate);
        let until = Instant::now() + timeout;
        while markers.iter().any(|m| done(m) < turn) {
            assert!(Instant::now() < until, "consumer did not finish on turn {turn}");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(done(&gpu.copy_fence), target);
        // SAFETY: both consumers have passed the copy fence. Read only the
        // fully written range, then unmap it before the next iteration.
        let mismatch = unsafe {
            let mut data = std::ptr::null_mut();
            read.Map(0, None, Some(&mut data)).unwrap();
            let actual = std::slice::from_raw_parts(data.cast::<u8>(), SIZE);
            let mismatch = actual.iter().zip(&expected).position(|(a,b)| a != b);
            read.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
            mismatch
        };
        assert_eq!(mismatch, None, "readback on turn {turn}");
    }
    // SAFETY: the final readback has landed and the mapping is no longer used.
    unsafe { upload.Unmap(0, None) };
    eprintln!("32 early and 32 control uploads, both consumers ordered, 1536000 bytes verified");
}

#[test]
#[ignore = "needs a native D3D12 device and its own process"]
fn submitted_uploads_land_before_owner_cleanup() {
    let gpu = host().expect("native D3D12 host");
    eprintln!("Adapter {}", wait_test_support::adapter_name(gpu));
    assert!(crate::perf_flags::opt_copy_batch());
    let _guard = gpu.submitted.lock().unwrap_or_else(|e| e.into_inner());
    const N: usize = 375;
    const BLOCK: usize = 64;
    const SIZE: usize = N * BLOCK;
    let bytes: Vec<u8> = (0..SIZE).map(|i| (i.wrapping_mul(53) ^ (i >> 6)) as u8).collect();
    let (upload, raw) = gpu.upload_buffer(Pool::Upload, SIZE as u64).expect("upload");
    let read = gpu.read_back_buffer(Pool::ReadBack, SIZE as u64).expect("readback");
    // SAFETY: a fresh, mapped upload buffer of SIZE bytes, not in use yet.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), raw, SIZE);
        upload.Unmap(0, None);
    }
    for overlap in [false, true] {
        let mut expected = vec![0u8; SIZE];
        let mut refs = Vec::new();
        for i in 0..N + usize::from(overlap) {
            let at = if i == N { BLOCK / 2 } else { (i * 47 % N) * BLOCK };
            let offset = (i % N) * BLOCK;
            expected[at..at + BLOCK].copy_from_slice(&bytes[offset..offset + BLOCK]);
            refs.push(CopyRef {
                class: CopyClass::Pieces,
                to: &read,
                from: &upload,
                at: at as u64,
                offset: offset as u64,
                len: BLOCK as u64,
            });
        }
        let target = gpu.copy_sent.load(Ordering::Acquire) + 1;
        gpu.send_upload_batch(1, &refs);
        assert_eq!(gpu.copy_sent.load(Ordering::Acquire), target);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        // SAFETY: both buffers and the queue are kept alive through completion.
        while unsafe { gpu.copy_fence.GetCompletedValue() } != target {
            assert!(std::time::Instant::now() < until, "copy fence did not land");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // SAFETY: the fence landed, so all SIZE bytes can be read here.
        let actual = unsafe {
            let mut data = std::ptr::null_mut();
            read.Map(0, None, Some(&mut data)).expect("map completed copy");
            let result = std::slice::from_raw_parts(data.cast::<u8>(), SIZE).to_vec();
            read.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
            result
        };
        assert_eq!(actual.iter().zip(&expected).position(|(a, b)| a != b), None);
        drop(refs);
        gpu.signal_copies();
        assert_eq!(gpu.copy_sent.load(Ordering::Acquire), target);
        eprintln!("{} bytes verified, overlap={overlap}, fence={target}", actual.len());
    }
}

#[test]
#[ignore = "native D3D12 copy and isolated texture queue"]
fn texture_pool_reuses_only_idle_pages_and_readback_matches_every_byte() {
    let Some(gpu) = host() else {
        eprintln!("No native D3D12 device. Skipping texture staging check.");
        return;
    };
    eprintln!("Adapter {}", wait_test_support::adapter_name(gpu));
    let _guard = gpu.submitted.lock().unwrap_or_else(|e| e.into_inner());
    const SIZE: usize = 32 << 20;
    const CUT: usize = SIZE / 4;
    let read = gpu.read_back_buffer(Pool::ReadBack, SIZE as u64).unwrap();
    let mut expected = vec![0u8; SIZE];
    let mut previous = None;
    let mut addresses = [0; 2];
    for number in 1..=8u64 {
        let mut cuts = Vec::new();
        for i in 0..4 {
            let (page, offset, mapped) = crate::texevents::upload_memory(CUT as u64).unwrap();
            assert_eq!(page.bytes, SIZE);
            assert_eq!(offset, (i * CUT) as u64);
            let bytes = &mut expected[i * CUT..(i + 1) * CUT];
            for (j, byte) in bytes.iter_mut().enumerate() {
                *byte = (j.wrapping_mul(37) ^ (j >> 11) ^ (i * 43) ^ (number as usize * 29)) as u8;
            }
            // SAFETY: this disjoint cut is mapped and owned by page, held
            // through the copy fence below. The source has CUT bytes.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), mapped, CUT) };
            cuts.push((page, offset));
        }
        let slot = (number as usize - 1) % 2;
        let address = cuts[0].0.resource.as_raw() as usize;
        if number <= 2 {
            addresses[slot] = address;
        }
        assert_ne!(addresses[0], addresses[1]);
        assert!(cuts.iter().all(|(p, _)| p.resource.as_raw() as usize == addresses[slot]));
        // With both mappings pinned, force a saturated worker to copy
        // a footprint with 252 bytes of trailing row padding omitted.
        // Use a new pattern so stale readback cannot pass.
        const TAIL: usize = (64 << 10) - 252;
        let rescue = (number == 8).then(|| {
            let bytes = &mut expected[SIZE - TAIL..];
            for b in bytes.iter_mut() {
                *b ^= 0xa5;
            }
            crate::texevents::saturated_upload_for_test(bytes)
        });
        let mut copies: Vec<_> = cuts.iter().map(|(p, offset)| CopyRef {
            class: CopyClass::Pieces, from: &p.resource, offset: *offset, to: &read, at: *offset, len: CUT as u64,
        }).collect();
        if let Some(page) = &rescue {
            copies.last_mut().unwrap().len -= TAIL as u64;
            copies.push(CopyRef {
                class: CopyClass::Pieces, from: &page.resource, offset: 0, to: &read, at: (SIZE - TAIL) as u64, len: TAIL as u64,
            });
        }
        let target = gpu.copy_sent.load(Ordering::Acquire) + 1;
        gpu.send_upload_batch(number, &copies);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            // SAFETY: the device and fence belong to this isolated test.
            let complete = dependency_progress(unsafe { gpu.copy_fence.GetCompletedValue() }).expect("device lost");
            if complete >= target {
                break;
            }
            assert!(std::time::Instant::now() < until, "texture pool copy did not land");
            std::thread::yield_now();
        }
        // SAFETY: all batch writes landed, the mapped readback covers SIZE
        // and the comparison completes before unmapping.
        let mismatch = unsafe {
            let mut data = std::ptr::null_mut();
            read.Map(0, None, Some(&mut data)).unwrap();
            let data = std::slice::from_raw_parts(data.cast::<u8>(), SIZE);
            let mismatch = data.iter().zip(&expected).position(|(a, b)| a != b);
            read.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
            mismatch
        };
        assert_eq!(mismatch, None, "turn {number}");
        // Simulate an owner that survives GPU completion by one more batch.
        drop(previous.take());
        previous = Some(cuts[0].0.clone());
    }
    drop(previous);
    let (own, offset, _) = crate::texevents::upload_memory((CUT + 512) as u64).unwrap();
    assert_eq!((offset, own.bytes), (0, CUT + 512));
    crate::texevents::upload_line();
    eprintln!("{} bytes verified, 2 distinct texture arenas, 6 reuses and saturated 65284-byte readback in 65536 bytes", 8 * SIZE);
}

#[test]
#[ignore = "native D3D12 texture allocator on a separate device"]
fn placed_texture_sizes_match_driver_queries() {
    let Some(gpu) = host() else {
        eprintln!("No native D3D12 device. Skipping size check.");
        return;
    };
    eprintln!("Adapter {}", wait_test_support::adapter_name(gpu));
    let mut sizes = Vec::new();
    for width in [16, 32, 64, 128, 512, 1024] {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: width,
            Height: width as u32,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            ..Default::default()
        };
        let (texture, bytes) = crate::texheap::texture(gpu, &desc, D3D12_RESOURCE_STATE_COPY_DEST, 0).unwrap();
        // SAFETY: the descriptor is taken from the live allocation above.
        let queried = unsafe { gpu.device.GetResourceAllocationInfo(0, &[texture.GetDesc()]).SizeInBytes };
        assert!(bytes > 0 && bytes != u64::MAX);
        assert_eq!(bytes, queried, "width {width}");
        sizes.push(bytes);
    }
    eprintln!("6 placement sizes matched driver queries: {sizes:?}");
}

#[test]
#[ignore = "isolated D3D12 adapter and texture heap"]
fn early_mips_stay_in_existing_blocks_and_ordered_copies_read_back() {
    let gpu = host().expect("native D3D12 host");
    eprintln!("Adapter {}", wait_test_support::adapter_name(gpu));
    let _guard = gpu.submitted.lock().unwrap_or_else(|e| e.into_inner());
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: 64,
        Height: 64,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        ..Default::default()
    };
    let place = |limit| crate::texheap::texture(gpu, &desc, D3D12_RESOURCE_STATE_COPY_DEST, limit);
    let cold = crate::texheap::bytes();
    assert!(place(1).is_none());
    assert_eq!(crate::texheap::bytes(), cold, "the speculative path initialized the allocator");
    let first = place(0).expect("normal retry").0;
    assert!(place(1).is_none(), "limit was ignored with an existing block");
    let before = crate::texheap::bytes().unwrap()[0];
    let mut textures = crate::texevents::check_early_placements(place);
    // Keep the seed alive through the growth check and verify the ordered
    // copies against 32 worker placements, including the priority range.
    assert_eq!(crate::texheap::bytes().unwrap()[0], before);
    drop(textures.drain(..textures.len() - 32));
    drop(first);
    const TILE: usize = 64 * 256;
    const SIZE: usize = TILE * 16;
    let (upload, offset, mapped) = crate::texevents::upload_memory(SIZE as u64).unwrap();
    let read = gpu.read_back_buffer(Pool::ReadBack, SIZE as u64).unwrap();
    let expected: Vec<u8> = (0..SIZE).map(|i| (i ^ (i >> 7) ^ (i >> 14)) as u8).collect();
    let mut tasks = Vec::new();
    for i in 0..16 {
        tasks.push(mip_wave::Task { op: i, source: None, dest: i });
    }
    for i in 0..16 {
        tasks.push(mip_wave::Task { op: 16+i, source: Some(i), dest: 16+i });
    }
    for i in 0..16 {
        tasks.push(mip_wave::Task { op: 32+i, source: Some(16+i), dest: i });
    }
    let (_lease, list) = gpu.small_list().unwrap();
    let mut states = [D3D12_RESOURCE_STATE_COPY_DEST; 32];
    let mut batches = 0;
    // SAFETY: all resource owners and the list lease survive the final
    // fence. The 256-byte rows and aligned offsets fit both allocations.
    unsafe {
        std::ptr::copy_nonoverlapping(expected.as_ptr(), mapped, SIZE);
        let plane = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(r),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let linear = |r: &ID3D12Resource, at| D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(r),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: at,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: desc.Format, Width: 64, Height: 64, Depth: 1, RowPitch: 256 },
                },
            },
        };
        mip_wave::ordered(&tasks, 32, |batch| {
            batches += 1;
            let mut barriers = Vec::new();
            let mut require = |i: usize, state| {
                if states[i] != state {
                    barriers.push(transition(&textures[i], states[i], state));
                    states[i] = state;
                }
            };
            for t in batch {
                if let Some(i) = t.source { require(i, D3D12_RESOURCE_STATE_COPY_SOURCE); }
                require(t.dest, D3D12_RESOURCE_STATE_COPY_DEST);
            }
            if !barriers.is_empty() { list.ResourceBarrier(&barriers); }
            for t in batch {
                let from = match t.source {
                    Some(i) => plane(&textures[i]),
                    None => linear(&upload.resource, offset + (t.op * TILE) as u64),
                };
                list.CopyTextureRegion(&plane(&textures[t.dest]), 0, 0, 0, &from, None);
            }
        });
        assert_eq!(batches, 3);
        for i in 0..16 {
            list.ResourceBarrier(&[transition(&textures[i], states[i], D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyTextureRegion(&linear(&read, (i * TILE) as u64), 0, 0, 0, &plane(&textures[i]), None);
        }
        list.Close().unwrap();
        let fence: ID3D12Fence = gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let queue = &gpu.queues[crate::queues::GRAPHICS];
        queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
        queue.Signal(&fence, 1).unwrap();
        let timeout = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while dependency_progress(fence.GetCompletedValue()).expect("device lost") < 1 {
            assert!(std::time::Instant::now() < timeout, "readback timed out");
            std::thread::yield_now();
        }
        let mut data = std::ptr::null_mut();
        read.Map(0, None, Some(&mut data)).unwrap();
        let mismatch = std::slice::from_raw_parts(data.cast::<u8>(), SIZE).iter().zip(&expected).position(|(a,b)| a != b);
        read.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
        assert_eq!(mismatch, None);
    }
    eprintln!("262144 bytes verified, 48 ordered copies, 3 batches, zero additional heap bytes");
}
