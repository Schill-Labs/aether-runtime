//! Deterministic offscreen workloads for the render-match geometry evidence profile.

use aether_render::*;
use glam::{Mat4, Vec3};
use serde_json::{Value, json};
use std::{env, fs, path::PathBuf, time::Instant};

const EXTENT: [u32; 2] = [192, 144];
const WARMUP: u64 = 3;
const FRAMES: u64 = 8;
const BUDGET: u64 = 64 * 1024;

fn path(state: GeometryPath) -> Value {
    json!({
        "supported": state.supported, "requested": state.requested, "active": state.active,
        "fallback": state.fallback.map(|reason| format!("{reason:?}")),
    })
}

fn adapter_json(info: &wgpu::AdapterInfo) -> Value {
    json!({
        "name": info.name, "vendor": info.vendor, "device": info.device,
        "backend": format!("{:?}", info.backend), "driver": info.driver,
        "driver_info": info.driver_info, "device_type": format!("{:?}", info.device_type),
        "class": format!("{:?}", AdapterClass::from_device_type(info.device_type)),
    })
}

fn rect_mesh(handle: u32) -> RenderMeshAsset {
    let vertices = [
        [-0.55, -0.55, 0.0],
        [0.55, -0.55, 0.0],
        [0.55, 0.55, 0.0],
        [-0.55, 0.55, 0.0],
    ]
    .map(|position| Vertex {
        position,
        normal: [0.0, 0.0, 1.0],
    })
    .to_vec();
    RenderMeshAsset {
        handle: RenderMeshHandle(handle),
        vertices,
        indices: vec![0, 1, 2, 0, 2, 3],
        texcoords: vec![],
        tangents: vec![],
        emission: [0.0; 3],
        generation: 1,
    }
}

fn scene(name: &str) -> RenderSceneSnapshot {
    let asset = |handle: u32| {
        let (vertices, indices) =
            generate_displaced_icosphere(24, 48, 1.0, 0.06 + handle as f32 * 0.002);
        RenderMeshAsset {
            handle: RenderMeshHandle(handle),
            vertices,
            indices,
            texcoords: vec![],
            tangents: vec![],
            emission: [0.0; 3],
            generation: 1,
        }
    };
    let many = matches!(name, "over_budget" | "cold_travel");
    let meshes = if many {
        (0..12).map(asset).collect()
    } else {
        vec![asset(0)]
    };
    let entities = (0..12)
        .map(|i| RenderEntityDesc {
            id: u64::from(i) + 1,
            transform: Mat4::from_translation(Vec3::new(
                (i % 4) as f32 * 2.4 - 3.6,
                (i / 4) as f32 * 2.4 - 2.4,
                -4.0,
            ))
            .to_cols_array_2d(),
            mesh: RenderMeshHandle(if many { i } else { 0 }),
            material: RenderMaterialHandle(1),
            generation: 1,
            ..Default::default()
        })
        .collect();
    let mut snapshot = RenderSceneSnapshot {
        meshes,
        entities,
        materials: vec![
            RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                base_color_factor: [0.9, 0.1, 0.04, 1.0],
                generation: 1,
                ..Default::default()
            },
            RenderMaterialDesc {
                handle: RenderMaterialHandle(2),
                base_color_factor: [0.03, 0.25, 0.9, 1.0],
                generation: 1,
                ..Default::default()
            },
        ],
        directional_light: Some(Light {
            direction: [0.35, 0.65, 0.65],
            color: [1.0; 3],
            intensity: 3.0,
        }),
        ..Default::default()
    };
    if name == "mixed_scene" {
        snapshot.meshes.push(rect_mesh(12));
        snapshot.entities.push(RenderEntityDesc {
            id: 13,
            mesh: RenderMeshHandle(12),
            material: RenderMaterialHandle(2),
            generation: 1,
            ..Default::default()
        });
        snapshot.water_volumes.push(RenderWaterVolumeDesc {
            entity_id: 14,
            bounds_min: [-4.0, -3.0, -5.0],
            bounds_max: [4.0, -2.7, 1.0],
            ..Default::default()
        });
    }
    snapshot
}

fn update(name: &str, tick: u64, snapshot: &mut RenderSceneSnapshot) -> RenderCameraDef {
    let mut camera = RenderCameraDef {
        eye: [0.0, 0.0, 1.0],
        target: [0.0, 0.0, -4.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 62.0,
        znear: 0.1,
        zfar: 320.0,
    };
    match (name, tick) {
        ("shared_asset", _) if tick < WARMUP + 2 => {
            for entity in &mut snapshot.entities[2..] {
                entity.visible = false;
            }
        }
        ("shared_asset", t) if t == WARMUP + 2 => {
            for entity in &mut snapshot.entities[2..] {
                entity.visible = true;
                entity.generation += 1;
            }
        }
        ("shared_asset", t) if t >= WARMUP + 4 => camera.eye[2] = 27.0,
        ("cold_travel", t) if t >= WARMUP => match (t - WARMUP) % 4 {
            0 => camera.eye[2] = 22.0,
            1 => camera.target[2] = 40.0,
            2 => {
                camera.eye = [12.0, 4.0, -35.0];
                camera.target = [0.0, 0.0, -4.0];
            }
            _ => {}
        },
        ("entity_churn", t) if t >= WARMUP => {
            snapshot.entities.retain(|entity| entity.id <= 12);
            snapshot.entities[2].visible = t % 2 == 0;
            snapshot.entities[2].generation += 1;
            if t % 2 == 0 {
                snapshot.entities.push(RenderEntityDesc {
                    id: 13,
                    generation: t,
                    ..Default::default()
                });
            }
        }
        ("read_faults_and_replacement", t) if t == WARMUP + 3 => {
            snapshot.meshes[0].generation += 1;
            for vertex in &mut snapshot.meshes[0].vertices {
                vertex.position[0] *= 0.75;
            }
        }
        _ => {}
    }
    snapshot.camera = Some(camera);
    snapshot.scene_generation = tick;
    camera
}

fn source_geometry_bytes(snapshot: &RenderSceneSnapshot) -> Vec<u8> {
    let mut bytes = Vec::new();
    for mesh in &snapshot.meshes {
        bytes.extend(mesh.handle.0.to_le_bytes());
        bytes.extend(mesh.generation.to_le_bytes());
        bytes.extend((mesh.vertices.len() as u64).to_le_bytes());
        bytes.extend((mesh.indices.len() as u64).to_le_bytes());
        for vertex in &mesh.vertices {
            for value in vertex.position.into_iter().chain(vertex.normal) {
                bytes.extend(value.to_le_bytes());
            }
        }
        for index in &mesh.indices {
            bytes.extend(index.to_le_bytes());
        }
    }
    bytes
}

fn sample_frame(frame: GeometryFrame, sample: GeometryGpuSample, tick: u64, sync_ns: u64) -> Value {
    let stats = frame.accounting_only;
    json!({
        "tick": tick, "frame_id": frame.frame_id, "gpu_submitted": frame.gpu_submitted,
        "micromesh": path(frame.micromesh), "visibility_buffer": path(frame.visibility_buffer),
        "pixel_error": frame.pixel_error, "skinned": frame.has_skinned_geometry, "water": frame.water_pass,
        "micromesh_instances": frame.micromesh_instances,
        "micromesh_instance_upload_bytes": frame.micromesh_instance_upload_bytes,
        "source": frame.source.map(|source| json!({
            "unique_assets": source.unique_assets, "unique_source_triangles": source.unique_source_triangles,
            "instances": source.instances, "potential_full_detail_triangles": source.potential_full_detail_triangles,
        })),
        "allocation": frame.allocation.map(|allocation| json!({
            "kind": "wgpu-logical-buffer-size", "id": allocation.id, "vertex_bytes": allocation.vertex_bytes,
            "index_bytes": allocation.index_bytes, "descriptor_bytes": allocation.descriptor_bytes,
            "instance_bytes": allocation.instance_bytes, "scratch_buffer_bytes": allocation.scratch_buffer_bytes,
            "diagnostics_readback_bytes": allocation.diagnostics_readback_bytes,
        })),
        "accounting_only": { "budget_bytes": stats.budget_bytes, "modeled_resident_bytes": stats.resident_bytes },
        "page_activity": frame.page_activity.map(|pages| json!({
            "budget_bytes": pages.budget_bytes, "resident_geometry_bytes": pages.resident_geometry_bytes,
            "resident_pages": pages.resident_pages, "staging_bytes": pages.staging_bytes,
            "temporary_bytes": pages.temporary_bytes, "requests": pages.requests, "uploads": pages.uploads,
            "upload_bytes": pages.upload_bytes, "misses": pages.misses, "evictions": pages.evictions,
        })),
        "cull": sample.cull.map(|cull| json!({
            "selected_clusters": cull.visible_meshlets, "selected_triangles": cull.visible_triangles,
            "indirect_triangles": cull.indirect_triangles(), "detail_clusters": cull.lod0_drawn,
            "coarse_clusters": cull.lod_coarse_drawn,
        })),
        "cpu_scene_sync_ns": sync_ns, "cpu_prepare_ns": frame.cpu_prepare_ns,
        "cpu_submit_ns": frame.cpu_submit_ns, "timestamp_ns": sample.timestamp_ns,
    })
}

#[test]
fn geometry_cpu_stub_and_asset_identity() {
    assert_eq!(
        AdapterClass::from_device_type(wgpu::DeviceType::Cpu),
        AdapterClass::Software
    );
    assert_eq!(
        AdapterClass::from_device_type(wgpu::DeviceType::VirtualGpu),
        AdapterClass::Unknown
    );
    let mut renderer = Renderer::stub(8, 8);
    renderer
        .try_sync_scene_snapshot(&scene("shared_asset"))
        .unwrap();
    assert_eq!(
        renderer.geometry_capabilities().adapter_class,
        AdapterClass::CpuStub
    );
    assert!(renderer.last_geometry_frame().is_none());
    renderer.set_visbuffer_enabled(true);
    assert!(!renderer.frame());
    let frame = *renderer.last_geometry_frame().unwrap();
    assert_eq!(frame.micromesh.fallback, Some(GeometryFallback::CpuStub));
    assert!(frame.micromesh.requested);
    assert!(!frame.micromesh.supported);
    assert!(!frame.micromesh.active);
    let source = frame.source.unwrap();
    assert_eq!(source.unique_assets, Some(1));
    assert_eq!(source.instances, 12);
    assert_eq!(
        source.potential_full_detail_triangles,
        12 * source.unique_source_triangles.unwrap()
    );
    assert!(frame.allocation.is_none() && frame.page_activity.is_none());
    assert!(renderer.poll_geometry_gpu_samples().unwrap().is_empty());
    assert_eq!(
        MeshletCullStats {
            visible_triangles: 120,
            dropped_indirect_triangles: 20,
            ..Default::default()
        }
        .indirect_triangles(),
        100
    );
    renderer.set_micromesh_enabled(false);
    assert!(renderer.last_geometry_frame().unwrap().micromesh.requested);
    renderer.frame();
    assert_eq!(
        renderer.last_geometry_frame().unwrap().micromesh.fallback,
        Some(GeometryFallback::Disabled)
    );
}

#[test]
fn geometry_qualification_capture() {
    let archive = env::var_os("AETHER_GEOMETRY_CAPTURE").map(PathBuf::from);
    let required = env::var_os("AETHER_REQUIRE_GPU").is_some();
    let software = env::var_os("AETHER_GEOMETRY_SOFTWARE").is_some();
    let backends = match env::var("AETHER_GEOMETRY_BACKEND").as_deref() {
        Ok("dx12") => wgpu::Backends::DX12,
        Ok("vulkan") => wgpu::Backends::VULKAN,
        Ok("metal") => wgpu::Backends::METAL,
        Err(env::VarError::NotPresent) => wgpu::Backends::PRIMARY,
        other => panic!("invalid AETHER_GEOMETRY_BACKEND: {other:?}"),
    };
    let fixture_settings = json!({
        "micromesh": true, "visibility_buffer": true, "pixel_error": 1.5, "taa": false,
        "ssr": false, "bounce": false, "snapshot_ground": false, "render_scale": 1,
        "quality_preset": "renderer_default", "modeled_budget_bytes": BUDGET,
    });
    let skip = |reason: &str, adapter: Option<Value>| {
        let status = if required { "failed" } else { "skipped" };
        let record = json!({
            "status": status, "reason": reason, "adapter": adapter, "requested": fixture_settings,
            "requested_backends": format!("{backends:?}"), "software_requested": software,
        });
        if let Some(root) = &archive {
            fs::write(
                root.join("capture.json"),
                serde_json::to_vec_pretty(&record).unwrap(),
            )
            .unwrap();
        }
        eprintln!("geometry qualification {status}: {record}");
        assert!(!required, "AETHER_REQUIRE_GPU was set: {reason}");
    };
    let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: software,
        ..Default::default()
    }));
    let Ok(adapter) = adapter else {
        skip("no requested wgpu adapter", None);
        return;
    };
    let info = adapter.get_info();
    let adapter_record = adapter_json(&info);
    let class = AdapterClass::from_device_type(info.device_type);
    if (required && class != AdapterClass::Physical)
        || (!software && class != AdapterClass::Physical)
        || (software && class != AdapterClass::Software)
    {
        skip(
            "requested adapter class was not available",
            Some(adapter_record),
        );
        return;
    }
    let features = adapter.features();
    if !features.contains(
        wgpu::Features::MULTI_DRAW_INDIRECT_COUNT | wgpu::Features::INDIRECT_FIRST_INSTANCE,
    ) {
        skip(
            "adapter lacks indirect count or first-instance support",
            Some(adapter_record),
        );
        return;
    }
    let mut renderer = pollster::block_on(Renderer::open_offscreen_on_adapter(
        EXTENT[0], EXTENT[1], &adapter, false,
    ))
    .expect("open supported adapter");
    let caps = renderer.geometry_capabilities();
    if !caps.gpu_timestamps {
        skip("adapter lacks GPU encoder timestamps", Some(adapter_record));
        return;
    }
    eprintln!("geometry qualification adapter: {adapter_record}");
    renderer.set_snapshot_default_ground(false);
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    renderer.configure_meshlet_streaming_budget(BUDGET);
    renderer.set_visbuffer_enabled(true);
    renderer.set_micromesh_pixel_error(1.5);

    for name in [
        "shared_asset",
        "over_budget",
        "mixed_scene",
        "entity_churn",
        "cold_travel",
        "read_faults_and_replacement",
    ] {
        let mut snapshot = scene(name);
        let mut frames = Vec::new();
        let mut image = Vec::new();
        let mut trace = Vec::new();
        let mut content = source_geometry_bytes(&snapshot);
        if name == "mixed_scene" {
            let mesh = snapshot.meshes.last().unwrap();
            renderer
                .register_skinned_mesh(&SkinnedMeshDesc {
                    entity_id: 13,
                    indexed_draw_index: None,
                    positions: mesh.vertices.iter().map(|v| v.position).collect(),
                    normals: mesh.vertices.iter().map(|v| v.normal).collect(),
                    uvs: vec![[0.0; 2]; 4],
                    tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
                    indices: mesh.indices.clone(),
                    joints: vec![[0; 4]; 4],
                    weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
                    morph_deltas: vec![],
                })
                .unwrap();
        }
        for tick in 0..WARMUP + FRAMES {
            let camera = update(name, tick, &mut snapshot);
            if name == "read_faults_and_replacement" && tick == WARMUP + 3 {
                content.extend(source_geometry_bytes(&snapshot));
            }
            if name == "mixed_scene" {
                let bone = Mat4::from_translation(Vec3::new((tick as f32 - 6.0) * 0.15, 0.0, 0.0));
                renderer
                    .upload_skinning_frame(&SkinningUpload {
                        entity_id: 13,
                        bones: vec![bone.to_cols_array_2d()],
                        morph_weights: [0.0; MAX_ARKIT_MORPHS],
                    })
                    .unwrap();
            }
            let start = Instant::now();
            renderer.try_sync_scene_snapshot(&snapshot).unwrap();
            let sync_ns = start.elapsed().as_nanos() as u64;
            if tick == WARMUP {
                renderer.set_geometry_telemetry(true);
            }
            assert!(renderer.frame(), "{name} tick {tick} did not submit");
            let frame = *renderer.last_geometry_frame().unwrap();
            if name == "mixed_scene" {
                assert!(frame.has_skinned_geometry && frame.water_pass);
                assert!(
                    frame.micromesh.active
                        || frame.micromesh.fallback == Some(GeometryFallback::SkinnedGeometry)
                );
            } else {
                assert!(
                    frame.micromesh.active && frame.visibility_buffer.active,
                    "{name}: {frame:?}"
                );
            }
            trace.push(json!({
                "tick": tick, "eye": camera.eye, "target": camera.target, "up": camera.up,
                "fovy_deg": camera.fovy_deg, "znear": camera.znear, "zfar": camera.zfar,
                "entities": snapshot.entities.iter().map(|e| json!([e.id, e.mesh.0, e.material.0, e.visible, e.transform])).collect::<Vec<_>>(),
                "asset_generations": snapshot.meshes.iter().map(|m| m.generation).collect::<Vec<_>>(),
            }));
            if tick < WARMUP {
                continue;
            }
            let rgba = pollster::block_on(renderer.capture_rgba()).unwrap();
            assert_eq!(rgba.len(), (EXTENT[0] * EXTENT[1] * 4) as usize);
            if name != "cold_travel" || camera.target[2] < 0.0 {
                assert!(
                    rgba.as_chunks::<4>()
                        .0
                        .iter()
                        .any(|px| px[..3] != rgba[..3]),
                    "blank capture for {name} tick {tick}"
                );
            }
            image.extend(rgba);
            let samples = renderer.poll_geometry_gpu_samples().unwrap();
            assert_eq!(samples.len(), 1, "{name} tick {tick}: {samples:?}");
            let sample = samples[0];
            assert_eq!(sample.frame_id, frame.frame_id);
            assert!(
                sample.timestamp_ns.is_some(),
                "{name} tick {tick}: {sample:?}"
            );
            assert_eq!(sample.cull.is_some(), frame.micromesh.active);
            if let Some(cull) = sample.cull {
                assert!(cull.dropped_indirect_triangles <= cull.visible_triangles);
                assert!(frame.allocation.unwrap().vertex_bytes > 0);
                if name == "shared_asset" {
                    assert!(cull.indirect_triangles() > 0, "{frame:?}");
                    assert_eq!(frame.source.unwrap().unique_assets, Some(1));
                }
            }
            frames.push(sample_frame(frame, sample, tick, sync_ns));
        }
        renderer.set_geometry_telemetry(false);
        if name == "mixed_scene" {
            assert!(renderer.unregister_skinned_mesh(13));
            renderer.try_sync_scene_snapshot(&snapshot).unwrap();
            assert!(renderer.frame());
            let frame = renderer.last_geometry_frame().unwrap();
            assert!(!frame.has_skinned_geometry && frame.water_pass);
            assert!(
                frame.micromesh.active
                    || frame.micromesh.fallback == Some(GeometryFallback::WaterVolumes)
            );
        }
        if let Some(root) = &archive {
            let dir = root.join(name);
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("frames.rgba"), image).unwrap();
            fs::write(dir.join("geometry.bin"), content).unwrap();
            fs::write(dir.join("trace.json"), serde_json::to_vec(&trace).unwrap()).unwrap();
            fs::write(
                dir.join("frames.json"),
                serde_json::to_vec_pretty(&frames).unwrap(),
            )
            .unwrap();
        }
    }
    renderer.set_visbuffer_enabled(false);
    assert!(renderer.frame());
    assert_eq!(
        renderer.last_geometry_frame().unwrap().micromesh.fallback,
        Some(GeometryFallback::SnapshotNeedsVisibilityBuffer)
    );
    renderer.set_visbuffer_enabled(true);
    renderer.set_geometry_telemetry(true);
    for _ in 0..4 {
        assert!(renderer.frame());
    }
    assert_eq!(renderer.geometry_samples_dropped(), 1);
    let last = renderer.last_geometry_frame().unwrap().frame_id;
    pollster::block_on(renderer.capture_rgba()).unwrap();
    let samples = renderer.poll_geometry_gpu_samples().unwrap();
    assert_eq!(
        samples.iter().map(|s| s.frame_id).collect::<Vec<_>>(),
        [last - 3, last - 2, last - 1]
    );
    if let Some(root) = &archive {
        let report = json!({
            "status": "rendered", "adapter": adapter_record, "requested": fixture_settings,
            "capabilities": {
                "micromesh": caps.micromesh, "visibility_buffer": caps.visibility_buffer,
                "gpu_timestamps": caps.gpu_timestamps, "gpu_paging": caps.gpu_paging,
                "enabled_features": format!("{:?}", caps.enabled_features),
            },
            "extent": EXTENT, "warmup_ticks": WARMUP,
            "build": env::current_exe().unwrap(),
        });
        fs::write(
            root.join("capture.json"),
            serde_json::to_vec_pretty(&report).unwrap(),
        )
        .unwrap();
    }
}
