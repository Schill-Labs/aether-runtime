use super::*;
use crate::{
    Camera, RenderEntityDesc, RenderMaterialDesc, RenderMeshHandle, RenderSceneSnapshot, Renderer,
    Vertex,
};
use std::time::{Duration, Instant};

fn grid(handle: u32) -> RenderMeshAsset {
    let n = 24;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut texcoords = Vec::new();
    for y in 0..=n {
        for x in 0..=n {
            let u = x as f32 / n as f32;
            let v = y as f32 / n as f32;
            vertices.push(Vertex {
                position: [
                    u * 2.0 - 1.0,
                    v * 2.0 - 1.0,
                    0.07 * (u * 18.0).sin() * (v * 21.0).sin(),
                ],
                normal: [0.0, 0.0, 1.0],
            });
            texcoords.push([u, v]);
            if x < n && y < n {
                let a = y * (n + 1) + x;
                let b = a + n + 1;
                indices.extend([a, a + 1, b, a + 1, b + 1, b]);
            }
        }
    }
    RenderMeshAsset {
        handle: RenderMeshHandle(handle),
        vertices,
        indices,
        texcoords,
        tangents: Vec::new(),
        emission: [0.0; 3],
        generation: 7,
    }
}

struct ArchiveFile(std::path::PathBuf);

impl ArchiveFile {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        Self(std::env::temp_dir().join(format!(
            "aether-amlp-{}-{}.bin",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }

    fn write(&self, bytes: &[u8]) {
        std::fs::write(&self.0, bytes).unwrap();
    }
}

impl Drop for ArchiveFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn archive_bytes(asset: &CookedMeshletAsset) -> Vec<u8> {
    let mut raw = Vec::new();
    asset.write(&mut raw).unwrap();
    raw
}

fn pinned_plus_slots(assets: &[&CookedMeshletAsset], slots: u32) -> u64 {
    let mut root = 0;
    let mut slot = [0; 3];
    for page in assets.iter().flat_map(|asset| &asset.pages) {
        if page.parent == NO_PARENT {
            root += page.len() as u64;
        } else {
            for (n, count) in slot.iter_mut().zip(page.counts()) {
                *n = (*n).max(count);
            }
        }
    }
    root + bytes_for(slot) * u64::from(slots)
}

#[test]
fn amlp_v2_round_trips_geometry_and_rejects_malformed_directory_and_payload() {
    let mesh = grid(42);
    let original = CookedMeshletAsset::cook(&mesh).unwrap();
    assert_eq!(original.draw_capacity().0 as usize, mesh.indices.len() / 3);
    assert!(
        pinned_plus_slots(&[&original], 0) < original.pages.iter().map(|p| p.len() as u64).sum()
    );
    let mut bytes = archive_bytes(&original);
    assert_eq!(
        bytes,
        archive_bytes(&CookedMeshletAsset::cook(&mesh).unwrap()),
        "cooking is deterministic"
    );
    let start = payload_start(original.pages.len()) as usize;
    assert_eq!(start % MESHLET_PAGE_TARGET_BYTES, 0);
    assert_eq!(
        bytes.len(),
        start + original.pages.len() * MESHLET_PAGE_TARGET_BYTES
    );
    let file = ArchiveFile::new();
    file.write(&bytes);
    {
        let opened = CookedMeshletAsset::open(&file.0).unwrap();
        assert_eq!((opened.asset_id(), opened.generation()), (42, 7));
        assert_eq!(original.pages(), opened.pages());
        assert_eq!(bytes, archive_bytes(&opened));
    }
    let detail = original
        .pages
        .iter()
        .position(|p| p.parent != NO_PARENT)
        .unwrap();
    let block = start + detail * MESHLET_PAGE_TARGET_BYTES;
    bytes[block] ^= 1;
    file.write(&bytes);
    {
        let opened =
            CookedMeshletAsset::open(&file.0).expect("directory opens without reading detail");
        assert_eq!(
            opened.read_page(detail).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(opened.read_page(0).is_ok());
    }
    let mut malformed = original.read_page(detail).unwrap();
    let p = original.pages[detail];
    let first_index = p.vertex_count as usize * STRIDES[0];
    malformed[first_index..first_index + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(!valid_payload(p, &malformed));
    bytes[DIRECTORY_START + detail * 64] ^= 2;
    file.write(&bytes);
    assert!(CookedMeshletAsset::open(&file.0).is_err());
    bytes[DIRECTORY_START + detail * 64] ^= 2;
    file.write(&bytes[..bytes.len() - 1]);
    assert!(CookedMeshletAsset::open(&file.0).is_err());
    bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
    file.write(&bytes);
    assert!(CookedMeshletAsset::open(&file.0).is_err());
}

fn open_renderer(backend: wgpu::Backends) -> Option<Renderer> {
    let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(backend));
    let adapter = match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    })) {
        Ok(adapter) => adapter,
        Err(error) => {
            eprintln!("SKIP geometry residency {backend:?}: {error}");
            return None;
        }
    };
    if !adapter
        .features()
        .contains(wgpu::Features::MULTI_DRAW_INDIRECT_COUNT)
    {
        eprintln!(
            "SKIP geometry residency {backend:?}: {} lacks MULTI_DRAW_INDIRECT_COUNT",
            adapter.get_info().name
        );
        return None;
    }
    Some(
        pollster::block_on(Renderer::open_offscreen_on_adapter(
            160, 120, &adapter, false,
        ))
        .expect("offscreen renderer"),
    )
}

#[test]
fn gpu_page_priority_hysteresis_and_read_recovery() {
    let Some(renderer) = open_renderer(wgpu::Backends::VULKAN) else {
        return;
    };
    let gpu = renderer.gpu.as_ref().unwrap();
    let a = Arc::new(CookedMeshletAsset::cook(&grid(1)).unwrap());
    let b = Arc::new(CookedMeshletAsset::cook(&grid(2)).unwrap());
    let mut stats = MeshletStreamingStats {
        budget_bytes: pinned_plus_slots(&[&a, &b], 1),
        ..Default::default()
    };
    let mut stream = MeshletPageStreamer::build(
        &gpu.device,
        &gpu.queue,
        &[(Some(a), false), (Some(b), false)],
        &mut stats,
        None,
    )
    .unwrap();
    let mut candidates = stream
        .pages
        .iter()
        .enumerate()
        .filter(|(_, p)| p.parent.is_some_and(|id| stream.pages[id].parent.is_none()));
    let (a, _) = candidates.next().unwrap();
    let (b, _) = candidates.find(|(_, p)| p.asset == 1).unwrap();
    let (tx, rx) = mpsc::sync_channel(PAGES_PER_FRAME);
    let worker = PageIo(Some(tx));
    assert!(page_priority(1.0, true, false) > page_priority(10.0, false, true));
    assert!(page_priority(0.75, true, false) > 0.0);
    assert_eq!(page_priority(0.68, true, false), 0.0);
    assert!(page_priority(0.68, true, true) > 0.0);
    stream.priorities[a] = 3.0;
    stream.priorities[b] = 0.9;
    stream.select_targets();
    assert_eq!(stream.ranked, [a], "demand must outrank prefetch");
    stream.request_pages(&worker);
    let old = rx.try_recv().unwrap();
    assert_eq!(old.id, a);
    stream.priorities[a] = 0.0;
    stream.priorities[b] = 3.0;
    stream.select_targets();
    stream.collect_reads();
    assert!(
        old.canceled.load(Ordering::Relaxed),
        "a teleport cancels stale reads"
    );
    let stale = old.asset.upgrade().unwrap().read_page(old.page).unwrap();
    old.reply
        .send(ReadResult {
            id: a,
            result: Some(Ok(stale)),
        })
        .unwrap();
    stream.collect_reads();
    assert_eq!(stream.stats().canceled_reads_total, 1);
    stream.request_pages(&worker);
    let pending = rx.try_recv().unwrap();
    assert_eq!(pending.id, b);
    pending
        .reply
        .send(ReadResult {
            id: b,
            result: Some(Err(io::ErrorKind::UnexpectedEof.into())),
        })
        .unwrap();
    stream.collect_reads();
    stream.request_pages(&worker);
    assert!(rx.try_recv().is_err(), "short reads have a retry delay");
    assert_eq!(stream.stats().failed_reads_total, 1);
    stream.clock += RETRY_FRAMES;
    stream.request_pages(&worker);
    let retry = rx.try_recv().unwrap();
    let bytes = retry
        .asset
        .upgrade()
        .unwrap()
        .read_page(retry.page)
        .unwrap();
    retry
        .reply
        .send(ReadResult {
            id: b,
            result: Some(Ok(bytes)),
        })
        .unwrap();
    stream.collect_reads();
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    stream.upload_ready(&gpu.device, &mut encoder);
    gpu.queue.submit([encoder.finish()]);
    assert_ne!(stream.mappings[b][0], 0);
    stream.priorities[a] = 3.1;
    stream.priorities[b] = 3.0;
    stream.select_targets();
    assert_eq!(stream.ranked, [b], "small changes retain the resident page");
    assert!(
        stream.take_slot(&mut Vec::new()).is_none(),
        "the current winner cannot be evicted"
    );
    stream.priorities[a] = 4.0;
    stream.priorities[b] = 3.0;
    stream.select_targets();
    assert_eq!(
        stream.ranked,
        [a],
        "a higher-priority request can displace the previous winner"
    );
    stream.request_pages(&worker);
    let corrupt = rx.try_recv().unwrap();
    corrupt
        .reply
        .send(ReadResult {
            id: a,
            result: Some(Err(invalid("corrupt detail"))),
        })
        .unwrap();
    stream.collect_reads();
    stream.clock += RETRY_FRAMES;
    stream.request_pages(&worker);
    assert!(
        rx.try_recv().is_err(),
        "corrupt pages wait for a new asset generation"
    );
    assert_eq!(stream.stats().corrupt_pages_total, 1);
    assert_ne!(stream.mappings[stream.pages[a].parent.unwrap()][0], 0);
}

#[test]
fn gpu_cold_cache_limits_pending_reads_and_upload_batches() {
    let Some(renderer) = open_renderer(wgpu::Backends::VULKAN) else {
        return;
    };
    let g = renderer.gpu.as_ref().unwrap();
    let asset = Arc::new(CookedMeshletAsset::cook(&grid(1)).unwrap());
    let second = Arc::new(CookedMeshletAsset::cook(&grid(2)).unwrap());
    let mut stats = MeshletStreamingStats {
        budget_bytes: pinned_plus_slots(&[&asset, &second], 12),
        ..Default::default()
    };
    let mut stream = MeshletPageStreamer::build(
        &g.device,
        &g.queue,
        &[(Some(asset), false), (Some(second), false)],
        &mut stats,
        None,
    )
    .unwrap();
    let (tx, rx) = mpsc::sync_channel(PAGES_PER_FRAME);
    let worker = PageIo(Some(tx));
    for (id, page) in stream.pages.iter().enumerate() {
        if page
            .parent
            .is_some_and(|p| stream.pages[p].parent.is_none())
        {
            stream.priorities[id] = 3.0;
        }
    }
    stream.select_targets();
    assert!(stream.ranked.len() > PAGES_PER_FRAME);
    for _ in 0..8 {
        stream.request_pages(&worker);
    }
    let requests: Vec<_> = rx.try_iter().collect();
    assert_eq!(requests.len(), PAGES_PER_FRAME);
    assert_eq!(stream.reads.len(), PAGES_PER_FRAME);
    for job in requests {
        let bytes = job.asset.upgrade().unwrap().read_page(job.page).unwrap();
        job.reply
            .send(ReadResult {
                id: job.id,
                result: Some(Ok(bytes)),
            })
            .unwrap();
    }
    stream.collect_reads();
    let mut encoder = g.device.create_command_encoder(&Default::default());
    stream.upload_ready(&g.device, &mut encoder);
    let uploading = stream.stats();
    assert_eq!(uploading.pages_streamed_total, PAGES_PER_FRAME as u64);
    assert!(
        uploading.bytes_uploaded_total - stats.bytes_uploaded_total
            <= (PAGES_PER_FRAME * MESHLET_PAGE_TARGET_BYTES) as u64
    );
    assert!(
        uploading.staging_bytes > 0 && uploading.staging_bytes <= uploading.staging_limit_bytes
    );
    g.queue.submit([encoder.finish()]);
    wait_gpu(&renderer);
    assert_eq!(stream.stats().staging_bytes, 0);
}

fn camera(x: f32) -> Camera {
    Camera {
        eye: [x, 0.0, 2.2],
        target: [x, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 52.0,
        znear: 0.05,
        zfar: 80.0,
    }
}

fn wait_gpu(renderer: &Renderer) {
    renderer
        .gpu
        .as_ref()
        .unwrap()
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
}

#[test]
fn gpu_streamed_geometry_draws_under_budget_with_fallback_and_eviction() {
    for backend in [wgpu::Backends::VULKAN, wgpu::Backends::DX12] {
        let Some(mut r) = open_renderer(backend) else {
            continue;
        };
        let left = grid(11);
        let right = grid(22);
        let cooked_left = CookedMeshletAsset::cook(&left).unwrap();
        let cooked_right = CookedMeshletAsset::cook(&right).unwrap();
        let budget = pinned_plus_slots(&[&cooked_left, &cooked_right], 1);
        let minimum = pinned_plus_slots(&[&cooked_left, &cooked_right], 0);
        let file = ArchiveFile::new();
        file.write(&archive_bytes(&cooked_left));
        r.register_micromesh_asset(Arc::new(CookedMeshletAsset::open(&file.0).unwrap()));
        let mut snapshot = RenderSceneSnapshot {
            meshes: vec![left, right],
            materials: vec![RenderMaterialDesc {
                double_sided: true,
                base_color_factor: [0.9, 0.15, 0.04, 1.0],
                emissive_factor: [0.85, 0.02, 0.01],
                ..Default::default()
            }],
            entities: [(-12.0, 11), (12.0, 22), (24.0, 11)]
                .into_iter()
                .enumerate()
                .map(|(i, (x, mesh))| RenderEntityDesc {
                    id: i as u64 + 1,
                    mesh: RenderMeshHandle(mesh),
                    transform: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)).to_cols_array_2d(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        r.set_snapshot_default_ground(false);
        r.configure_meshlet_streaming_budget(budget);
        r.set_micromesh_pixel_error(0.1);
        r.set_visbuffer_enabled(true);
        r.try_sync_scene_snapshot(&snapshot).unwrap();
        let initial = r.meshlet_streaming_stats();
        assert_eq!(
            initial.total_pages as usize,
            cooked_left.pages.len() + cooked_right.pages.len()
        );
        assert_eq!(initial.resident_bytes, minimum);
        assert_eq!(initial.allocated_bytes, budget);
        assert!(initial.total_payload_bytes > budget);
        assert_eq!(
            initial.cpu_backing_payload_bytes,
            cooked_right
                .pages
                .iter()
                .map(|p| p.len() as u64)
                .sum::<u64>()
        );
        let mut timings = Vec::new();
        let mut previous = initial;
        for (visit, x) in [-12.0, 12.0, 24.0, 12.0].into_iter().enumerate() {
            r.set_camera(camera(x));
            if visit == 0 {
                assert!(r.frame());
                let cold = r.micromesh_stats().unwrap().unwrap();
                assert!(cold.lod_coarse_drawn > 0 && cold.visible_triangles > 0);
                assert_eq!(r.meshlet_streaming_stats().pages_streamed_total, 0);
            }
            // Exercise ordered slot reuse with multiple submissions outstanding.
            for _ in 0..3 {
                assert!(r.frame());
            }
            let visit_started = Instant::now();
            let pages_before = previous.pages_streamed_total;
            for _ in 0..20 {
                let start = Instant::now();
                assert!(r.frame());
                let submitted = r.meshlet_streaming_stats();
                assert!(submitted.staging_bytes <= submitted.staging_limit_bytes);
                wait_gpu(&r);
                timings.push(start.elapsed().as_secs_f64() * 1000.0);
                let stats = r.meshlet_streaming_stats();
                assert!(stats.allocated_bytes <= budget && stats.resident_bytes <= budget);
                assert!(
                    visit_started.elapsed() < Duration::from_secs(5),
                    "page load stalled"
                );
                std::thread::yield_now();
            }
            previous = r.meshlet_streaming_stats();
            assert!(
                previous.pages_streamed_total > pages_before,
                "{backend:?} visit {visit}: {previous:?}"
            );
            assert!(previous.evictions_total >= visit as u64);
            let cull = r.micromesh_stats().unwrap().unwrap();
            assert!(
                cull.visible_triangles > 0,
                "{backend:?} visit {visit}: {cull:?}"
            );
            let rgba = pollster::block_on(r.capture_rgba()).unwrap();
            assert!(
                red_pixels(&rgba) > 1000,
                "file/slot replacement must leave visible geometry at x={x}"
            );
        }
        snapshot.entities.push(RenderEntityDesc {
            id: 4,
            mesh: RenderMeshHandle(11),
            transform: Mat4::from_translation(Vec3::new(36.0, 0.0, 0.0)).to_cols_array_2d(),
            ..Default::default()
        });
        r.try_sync_scene_snapshot(&snapshot).unwrap();
        let shared = r.meshlet_streaming_stats();
        assert_eq!(shared.bytes_uploaded_total, previous.bytes_uploaded_total);
        assert_eq!(shared.resident_pages, previous.resident_pages);
        assert_eq!(shared.allocated_bytes, previous.allocated_bytes);

        // Restore an archive whose first detail is corrupt. Coarse coverage is immediately drawable.
        let file2 = ArchiveFile::new();
        snapshot.meshes[0].generation += 1;
        let replacement = CookedMeshletAsset::cook(&snapshot.meshes[0]).unwrap();
        let mut raw = archive_bytes(&replacement);
        for (id, p) in replacement.pages.iter().enumerate() {
            if p.parent != NO_PARENT {
                raw[payload_start(replacement.pages.len()) as usize
                    + id * MESHLET_PAGE_TARGET_BYTES] ^= 1;
            }
        }
        file2.write(&raw);
        r.register_micromesh_asset(Arc::new(CookedMeshletAsset::open(&file2.0).unwrap()));
        r.try_sync_scene_snapshot(&snapshot).unwrap();
        assert_eq!(r.meshlet_streaming_stats().pages_streamed_total, 0);
        r.set_camera(camera(-12.0));
        for _ in 0..20 {
            r.frame();
            wait_gpu(&r);
            if r.meshlet_streaming_stats().corrupt_pages_total > 0 {
                break;
            }
            std::thread::yield_now();
        }
        let corrupt = r.meshlet_streaming_stats();
        assert!(
            corrupt.corrupt_pages_total > 0 && corrupt.pages_streamed_total == 0,
            "{corrupt:?}"
        );
        assert!(r.micromesh_stats().unwrap().unwrap().lod_coarse_drawn > 0);
        let rgba = pollster::block_on(r.capture_rgba()).unwrap();
        assert!(red_pixels(&rgba) > 1000);
        r.configure_meshlet_streaming_budget(minimum - 1);
        assert_eq!(
            r.meshlet_streaming_stats().fallback,
            Some(MeshletStreamingFallback::CoarseBudget)
        );
        assert_eq!(r.meshlet_streaming_stats().allocated_bytes, 0);
        assert!(r.frame());
        let rgba = pollster::block_on(r.capture_rgba()).unwrap();
        assert!(red_pixels(&rgba) > 1000);
        let damaged_root = ArchiveFile::new();
        raw[payload_start(replacement.pages.len()) as usize] ^= 1;
        damaged_root.write(&raw);
        r.register_micromesh_asset(Arc::new(CookedMeshletAsset::open(&damaged_root.0).unwrap()));
        r.configure_meshlet_streaming_budget(budget);
        assert_eq!(
            r.meshlet_streaming_stats().fallback,
            Some(MeshletStreamingFallback::CoarseRead)
        );
        assert_eq!(r.meshlet_streaming_stats().allocated_bytes, 0);
        assert!(r.frame());
        assert!(red_pixels(&pollster::block_on(r.capture_rgba()).unwrap()) > 1000);
        timings.sort_by(f64::total_cmp);
        let quantile = |n: usize| timings[(timings.len() * n).div_ceil(100) - 1];
        eprintln!(
            "AMLP GPU {:?} {} samples={} p50_ms={:.3} p95_ms={:.3} p99_ms={:.3} streamed={previous:?}",
            backend,
            r.gpu.as_ref().unwrap().device.adapter_info().name,
            timings.len(),
            quantile(50),
            quantile(95),
            quantile(99),
        );
    }
}

fn red_pixels(rgba: &[u8]) -> usize {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .filter(|p| i32::from(p[0]) > i32::from(p[2]) + 35)
        .count()
}
