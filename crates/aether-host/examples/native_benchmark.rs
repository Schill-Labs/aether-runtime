//! Multi-resolution hardware GPU benchmark suite for Aether Engine:
//! - Photoreal Studio 720p..4K (Native Raster, 4-ray RT GI, and 4K AetherSR Quality 67% / Performance 50% + RT Denoiser + RCAS)
//! - Khronos Sponza 262k (alpha-cutout + double-sided + 4 RT-shadowed atrium point lights): 1080p & 4K Native/AetherSR
//! - Aether Compute Multi-FrameGen (2x / 4x) live GPU pass benchmark at 1080p
//!
//! Runs each configuration strictly sequentially with clean GPU session teardown between extents.

use aether_core::bench_support::{
    current_machine_label, sample_gpu_contention, Comparison, Direction, ReferenceSet,
};
use aether_host::app::{AppConfig, NativeAgentSession};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

fn bench_studio_resolution(
    out_dir: &Path,
    backend: wgpu::Backends,
    width: u32,
    height: u32,
) -> Result<Value, String> {
    let mut session = NativeAgentSession::open(AppConfig {
        width,
        height,
        backend,
        ray_traced_shadows: true,
        taa: true,
    })?;

    // 1. Raster + TAA + ACES
    session.call(
        "native_render_config",
        json!({
            "studio_mode": true,
            "taa": true,
            "render_scale": 1.0,
            "rcas_sharpness": 0.0,
            "rt_denoise": 0.0,
            "skylight_samples": 0,
            "reflection_samples": 0,
            "rt_gi": false,
            "tone_map": "aces",
            "exposure": 1.0,
            "reset_history": true
        }),
    )?;
    let raster_prof = session.call("native_profile_gpu", json!({ "warmup": 16, "frames": 60 }))?;
    let raster_png = out_dir.join(format!("studio_{width}x{height}_raster.png"));
    let raster_cap = session.call(
        "native_capture_png",
        json!({ "frames": 4, "path": raster_png.display().to_string() }),
    )?;

    // 2. HW RT Native (4-ray skylight GI + 1-ray RT reflections + TAA + ACES)
    session.call(
        "native_render_config",
        json!({
            "skylight_samples": 4,
            "reflection_samples": 1,
            "rt_gi": true,
            "rt_denoise": 0.65,
            "tone_map": "aces",
            "exposure": 1.0,
            "reset_history": true
        }),
    )?;
    let rt_prof = session.call("native_profile_gpu", json!({ "warmup": 16, "frames": 60 }))?;
    let rt_png = out_dir.join(format!("studio_{width}x{height}_rt_gi.png"));
    let rt_cap = session.call(
        "native_capture_png",
        json!({ "frames": 4, "path": rt_png.display().to_string() }),
    )?;
    let status = session.call("native_render_status", json!({}))?;

    let mut entry = json!({
        "extent": [width, height],
        "adapter": status["adapter"],
        "backend": status["backend"],
        "raster_taa_aces": {
            "profile": raster_prof,
            "quality": raster_cap["quality"],
            "png": raster_png.display().to_string(),
        },
        "hw_rt_gi_4ray_taa_aces": {
            "profile": rt_prof,
            "quality": rt_cap["quality"],
            "png": rt_png.display().to_string(),
        }
    });

    // At 4K, also benchmark AetherSR Quality (67%) & Performance (50%) + RCAS + RT Denoiser!
    if width >= 3840 {
        session.call(
            "native_set_render_scale",
            json!({ "render_scale": 0.67, "rcas_sharpness": 0.35, "rt_denoise": 0.65 }),
        )?;
        let q_prof = session.call("native_profile_gpu", json!({ "warmup": 16, "frames": 60 }))?;
        let q_png = out_dir.join(format!("studio_{width}x{height}_aethersr_qual_rt_gi.png"));
        let q_cap = session.call(
            "native_capture_png",
            json!({ "frames": 8, "path": q_png.display().to_string() }),
        )?;
        let q_status = session.call("native_render_status", json!({}))?;
        entry["aethersr_quality_67_rt_gi"] = json!({
            "render_extent": q_status["render_extent"],
            "profile": q_prof,
            "quality": q_cap["quality"],
            "png": q_png.display().to_string(),
        });

        session.call(
            "native_set_render_scale",
            json!({ "render_scale": 0.50, "rcas_sharpness": 0.45, "rt_denoise": 0.65 }),
        )?;
        let p_prof = session.call("native_profile_gpu", json!({ "warmup": 16, "frames": 60 }))?;
        let p_png = out_dir.join(format!("studio_{width}x{height}_aethersr_perf_rt_gi.png"));
        let p_cap = session.call(
            "native_capture_png",
            json!({ "frames": 8, "path": p_png.display().to_string() }),
        )?;
        let p_status = session.call("native_render_status", json!({}))?;
        entry["aethersr_perf_50_rt_gi"] = json!({
            "render_extent": p_status["render_extent"],
            "profile": p_prof,
            "quality": p_cap["quality"],
            "png": p_png.display().to_string(),
        });

        // Native 4K Path-Tracer-Parity RT (12 diffuse + 6 VNDF CV, exact Unreal holdout-beating preset)
        session.call(
            "native_render_config",
            json!({
                "skylight_samples": 12,
                "reflection_samples": 6,
                "rt_gi": true,
                "rt_denoise": 0.20,
                "render_scale": 1.0,
                "rcas_sharpness": 0.0,
                "tone_map": "aces",
                "exposure": 1.0,
                "reset_history": true
            }),
        )?;
        let parity_prof = session.call("native_profile_gpu", json!({ "warmup": 12, "frames": 48 }))?;
        let parity_png = out_dir.join(format!("studio_{width}x{height}_rt_gi_12x6.png"));
        let parity_cap = session.call(
            "native_capture_png",
            json!({ "frames": 16, "path": parity_png.display().to_string() }),
        )?;
        entry["hw_rt_gi_12x6_parity_4k"] = json!({
            "render_extent": [width, height],
            "profile": parity_prof,
            "quality": parity_cap["quality"],
            "png": parity_png.display().to_string(),
        });

        // 4K AetherSR Perf (50%) Path-Tracer-Parity RT (12 diffuse + 6 VNDF CV + RCAS)
        session.call(
            "native_set_render_scale",
            json!({ "render_scale": 0.50, "rcas_sharpness": 0.45, "rt_denoise": 0.20 }),
        )?;
        let parity_sr_prof = session.call("native_profile_gpu", json!({ "warmup": 12, "frames": 48 }))?;
        let parity_sr_status = session.call("native_render_status", json!({}))?;
        entry["aethersr_perf_50_12x6_parity_4k"] = json!({
            "render_extent": parity_sr_status["render_extent"],
            "profile": parity_sr_prof,
        });
    }

    Ok(entry)
}

fn bench_sponza_resolution(
    out_dir: &Path,
    backend: wgpu::Backends,
    sponza_path: &Path,
    width: u32,
    height: u32,
) -> Result<Value, String> {
    let mut session = NativeAgentSession::open(AppConfig {
        width,
        height,
        backend,
        ray_traced_shadows: true,
        taa: true,
    })?;

    let import_info = session.call(
        "native_load_sponza",
        json!({
            "path": sponza_path.display().to_string(),
            "convention": "gltf",
            "max_texture_dim": 2048,
            "with_lights": true
        }),
    )?;

    // 1. Native Raster + 4 Point Lights + TAA + ACES
    session.call(
        "native_render_config",
        json!({
            "taa": true,
            "render_scale": 1.0,
            "rcas_sharpness": 0.0,
            "rt_denoise": 0.0,
            "skylight_samples": 0,
            "reflection_samples": 0,
            "rt_gi": false,
            "tone_map": "aces",
            "exposure": 1.0,
            "reset_history": true
        }),
    )?;
    let raster_prof = session.call("native_profile_gpu", json!({ "warmup": 12, "frames": 48 }))?;
    let raster_png = out_dir.join(format!("sponza_{width}x{height}_raster.png"));
    let raster_cap = session.call(
        "native_capture_png",
        json!({ "frames": 4, "path": raster_png.display().to_string() }),
    )?;

    // 2. Native HW RT (2-ray skylight GI + 1-ray RT reflections + 4 RT-shadowed point lights + Denoiser + TAA + ACES)
    session.call(
        "native_render_config",
        json!({
            "skylight_samples": 2,
            "reflection_samples": 1,
            "rt_gi": true,
            "rt_denoise": 0.65,
            "tone_map": "aces",
            "exposure": 1.0,
            "reset_history": true
        }),
    )?;
    let rt_prof = session.call("native_profile_gpu", json!({ "warmup": 12, "frames": 48 }))?;
    let rt_png = out_dir.join(format!("sponza_{width}x{height}_rt_gi.png"));
    let rt_cap = session.call(
        "native_capture_png",
        json!({ "frames": 6, "path": rt_png.display().to_string() }),
    )?;

    // 3. AetherSR Quality (67% render scale + RCAS 0.35 + RT Denoiser 0.65 + 2-ray RT GI + 4 RT point lights)
    session.call(
        "native_set_render_scale",
        json!({ "render_scale": 0.67, "rcas_sharpness": 0.35, "rt_denoise": 0.65 }),
    )?;
    let sr_q_prof = session.call("native_profile_gpu", json!({ "warmup": 12, "frames": 48 }))?;
    let sr_q_png = out_dir.join(format!("sponza_{width}x{height}_aethersr_qual_rt_gi.png"));
    let sr_q_cap = session.call(
        "native_capture_png",
        json!({ "frames": 8, "path": sr_q_png.display().to_string() }),
    )?;
    let sr_q_status = session.call("native_render_status", json!({}))?;

    let mut entry = json!({
        "extent": [width, height],
        "triangles": import_info["imported"]["triangles"],
        "parts": import_info["imported"]["parts"],
        "uploaded_maps": import_info["uploaded_maps"],
        "point_lights": import_info["point_lights_added"],
        "raster_taa_aces": {
            "profile": raster_prof,
            "quality": raster_cap["quality"],
            "png": raster_png.display().to_string(),
        },
        "hw_rt_gi_2ray_taa_aces": {
            "profile": rt_prof,
            "quality": rt_cap["quality"],
            "png": rt_png.display().to_string(),
        },
        "aethersr_quality_67_rt_gi": {
            "render_extent": sr_q_status["render_extent"],
            "profile": sr_q_prof,
            "quality": sr_q_cap["quality"],
            "png": sr_q_png.display().to_string(),
        }
    });

    if width >= 3840 {
        session.call(
            "native_set_render_scale",
            json!({ "render_scale": 0.50, "rcas_sharpness": 0.45, "rt_denoise": 0.65 }),
        )?;
        let sr_p_prof = session.call("native_profile_gpu", json!({ "warmup": 12, "frames": 48 }))?;
        let sr_p_png = out_dir.join(format!("sponza_{width}x{height}_aethersr_perf_rt_gi.png"));
        let sr_p_cap = session.call(
            "native_capture_png",
            json!({ "frames": 8, "path": sr_p_png.display().to_string() }),
        )?;
        let sr_p_status = session.call("native_render_status", json!({}))?;
        entry["aethersr_perf_50_rt_gi"] = json!({
            "render_extent": sr_p_status["render_extent"],
            "profile": sr_p_prof,
            "quality": sr_p_cap["quality"],
            "png": sr_p_png.display().to_string(),
        });

        // 4K AetherSR Perf (50%) Full AAA VFX (RT GI + 4 RT Lights + Fog + God-Rays + Bloom + 256 Embers + RCAS)
        session.call(
            "native_set_atmosphere",
            json!({
                "fog_density": 0.009,
                "fog_height_falloff": 0.18,
                "fog_color": [0.52, 0.46, 0.40],
                "bloom_intensity": 0.22,
                "godray_strength": 0.32
            }),
        )?;
        session.call("native_spawn_particles", json!({ "clear": true, "origin": [-4.954, 1.08, -1.765], "count": 64, "step_dt": 0.08 }))?;
        session.call("native_spawn_particles", json!({ "origin": [3.901, 1.08, -1.765], "count": 64, "step_dt": 0.08 }))?;
        session.call("native_spawn_particles", json!({ "origin": [-4.954, 1.08, 1.154], "count": 64, "step_dt": 0.08 }))?;
        session.call("native_spawn_particles", json!({ "origin": [3.901, 1.08, 1.154], "count": 64, "step_dt": 0.08 }))?;
        let vfx4k_prof = session.call("native_profile_gpu", json!({ "warmup": 12, "frames": 48 }))?;
        let vfx4k_png = out_dir.join("sponza_3840x2160_aaa_vfx.png");
        let vfx4k_cap = session.call(
            "native_capture_png",
            json!({ "frames": 8, "path": vfx4k_png.display().to_string() }),
        )?;
        entry["aaa_vfx_4k_aethersr_perf_50"] = json!({
            "render_extent": sr_p_status["render_extent"],
            "profile": vfx4k_prof,
            "quality": vfx4k_cap["quality"],
            "png": vfx4k_png.display().to_string(),
        });
    }

    if width == 1920 {
        session.call(
            "native_set_render_scale",
            json!({ "render_scale": 0.67, "rcas_sharpness": 0.35, "rt_denoise": 0.65 }),
        )?;
        session.call(
            "native_set_atmosphere",
            json!({
                "fog_density": 0.009,
                "fog_height_falloff": 0.18,
                "fog_color": [0.52, 0.46, 0.40],
                "bloom_intensity": 0.22,
                "godray_strength": 0.32
            }),
        )?;
        session.call("native_spawn_particles", json!({ "clear": true, "origin": [-4.954, 1.08, -1.765], "count": 64, "step_dt": 0.08 }))?;
        session.call("native_spawn_particles", json!({ "origin": [3.901, 1.08, -1.765], "count": 64, "step_dt": 0.08 }))?;
        session.call("native_spawn_particles", json!({ "origin": [-4.954, 1.08, 1.154], "count": 64, "step_dt": 0.08 }))?;
        session.call("native_spawn_particles", json!({ "origin": [3.901, 1.08, 1.154], "count": 64, "step_dt": 0.08 }))?;
        let vfx_prof = session.call("native_profile_gpu", json!({ "warmup": 12, "frames": 48 }))?;
        let vfx_png = out_dir.join("sponza_1920x1080_aaa_vfx.png");
        let vfx_cap = session.call(
            "native_capture_png",
            json!({ "frames": 8, "path": vfx_png.display().to_string() }),
        )?;
        entry["aaa_vfx_fog_bloom_embers_aethersr"] = json!({
            "profile": vfx_prof,
            "quality": vfx_cap["quality"],
            "png": vfx_png.display().to_string(),
        });
    }

    Ok(entry)
}

fn bench_cpu_subsystems() -> Result<Value, String> {
    use std::time::Instant;

    // 1. 1,000-body 3D rigid-body physics step
    let mut world = aether_core::PhysicsWorld::default();
    world.add_body(aether_core::RigidBody::static_body(
        0,
        [0.0; 3],
        aether_core::Collider::Plane { normal: [0.0, 1.0, 0.0], offset: 0.0 },
    ));
    for i in 1..=1000u32 {
        let x = (i % 32) as f32 * 1.3 - 20.0;
        let z = (i / 32) as f32 * 1.3 - 20.0;
        world.add_body(aether_core::RigidBody::dynamic(
            i,
            [x, 1.0 + (i % 5) as f32 * 0.8, z],
            1.0,
            aether_core::Collider::Sphere { radius: 0.35 },
        ));
    }
    let t0 = Instant::now();
    for _ in 0..20 {
        world.step(1.0 / 60.0);
    }
    let physics_ms = t0.elapsed().as_secs_f64() * 1000.0 / 20.0;

    // 2. 10,000-vertex 2-bone LBS skeletal skinning
    let skeleton = aether_core::Skeleton {
        joints: vec![
            aether_core::Joint {
                name: "root".into(),
                parent: None,
                rest_translation: glam::Vec3::ZERO,
                rest_rotation: glam::Quat::IDENTITY,
                rest_scale: glam::Vec3::ONE,
            },
            aether_core::Joint {
                name: "child".into(),
                parent: Some(0),
                rest_translation: glam::Vec3::new(0.0, 1.0, 0.0),
                rest_rotation: glam::Quat::from_rotation_z(0.6),
                rest_scale: glam::Vec3::ONE,
            },
        ],
        inverse_bind_matrices: vec![
            glam::Mat4::IDENTITY,
            glam::Mat4::from_translation(glam::Vec3::new(0.0, -1.0, 0.0)),
        ],
    };
    let mats = skeleton.compute_skin_matrices(&skeleton.rest_poses());
    let verts: Vec<aether_core::SkinnedVertex> = (0..10_000)
        .map(|i| aether_core::SkinnedVertex {
            position: [(i % 100) as f32 * 0.01, (i / 100) as f32 * 0.02, 0.0],
            normal: [0.0, 0.0, 1.0],
            joints: [0, 1, 0, 0],
            weights: [0.4, 0.6, 0.0, 0.0],
        })
        .collect();
    let t1 = Instant::now();
    let mut skinned_count = 0usize;
    for _ in 0..20 {
        skinned_count = aether_core::skin_vertices(&verts, &mats).len();
    }
    let skinning_ms = t1.elapsed().as_secs_f64() * 1000.0 / 20.0;

    // 3. 48 kHz 3D spatial audio mix (512 frames x 8 voices + RIFF/WAV encode)
    let mut audio = aether_core::AudioEngine::new(48_000);
    let sfx = aether_core::synth_sfx(aether_core::SfxPreset::FireCrackle, 48_000);
    for i in 0..8u32 {
        let mut src = aether_core::AudioSource::new(i, [i as f32 - 3.5, 0.0, -2.0], sfx.clone(), 48_000);
        src.looping = true;
        audio.add_source(src);
    }
    let t2 = Instant::now();
    let mut wav_bytes = 0usize;
    for _ in 0..50 {
        let mix = audio.mix_stereo(512);
        wav_bytes = aether_core::encode_wav(&mix, 48_000).len();
    }
    let audio_mix_ms = t2.elapsed().as_secs_f64() * 1000.0 / 50.0;

    // 4. Real Lantern.glb 40% LOD decimation
    let lantern = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../public/scenes/photoreal-studio/Lantern.glb");
    let imported = aether_host::asset_import::import_asset(
        &lantern,
        &aether_host::asset_import::ImportOptions::default(),
    )?;
    let t3 = Instant::now();
    let lod = aether_host::asset_import::generate_lod_for_scene(&imported, 0.4);
    let lod_ms = t3.elapsed().as_secs_f64() * 1000.0;

    Ok(json!({
        "physics_1000_bodies_step_ms": physics_ms,
        "skeletal_lbs_10k_verts_ms": skinning_ms,
        "skeletal_lbs_verts": skinned_count,
        "spatial_audio_8voices_512frames_wav_ms": audio_mix_ms,
        "spatial_audio_wav_bytes": wav_bytes,
        "lantern_glb_lod_40pct_ms": lod_ms,
        "lantern_glb_triangles_before": imported.total_triangles,
        "lantern_glb_triangles_after": lod.total_triangles
    }))
}

fn bench_framegen(backend: wgpu::Backends, width: u32, height: u32) -> Result<Value, String> {
    let mut session = NativeAgentSession::open(AppConfig {
        width,
        height,
        backend,
        ray_traced_shadows: false,
        taa: true,
    })?;
    session.call("native_render_config", json!({ "studio_mode": true, "taa": true }))?;
    session.call("native_framegen_benchmark", json!({ "frames": 24 }))
}

/// Aether 4K timings against the Unreal reference numbers. Those numbers are unverified
/// estimates (see `bench/reference/unreal_rendering.json`), so every entry is labelled
/// `measured-vs-estimate`, and the render settings are not matched in quality.
fn unreal_4k_comparisons(studio: &[Value], refs: &ReferenceSet) -> Result<Value, String> {
    let machine = current_machine_label();
    let entry = studio
        .iter()
        .find(|e| e["extent"][0].as_u64() == Some(3840) && e["extent"][1].as_u64() == Some(2160));
    let mut out = Vec::new();
    if let Some(entry) = entry {
        for (label, ours_path, ref_id) in [
            (
                "studio 4K native 4-ray RT GI vs Unreal 4K native",
                &entry["hw_rt_gi_4ray_taa_aces"]["profile"]["total_median_ms"],
                "unreal_5_8_4.native_4k_p50_ms",
            ),
            (
                "studio 4K AetherSR 50% vs Unreal 4K TSR 50%",
                &entry["aethersr_perf_50_rt_gi"]["profile"]["total_median_ms"],
                "unreal_5_8_4.tsr50_4k_p50_ms",
            ),
        ] {
            if let Some(ours) = ours_path.as_f64() {
                let c = Comparison::new(
                    label,
                    ours,
                    refs.get(ref_id)?,
                    Direction::LowerIsBetter,
                    machine.as_deref(),
                );
                eprintln!("{}", c.headline());
                out.push(c.to_json());
            }
        }
    }
    Ok(Value::Array(out))
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut backend = wgpu::Backends::DX12;
    let mut backend_label = "dx12";
    let mut only_4k = false;
    let mut out_dir_arg: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--backend" => {
                let val = args
                    .next()
                    .ok_or_else(|| "expected dx12 or vulkan after --backend".to_string())?;
                match val.to_ascii_lowercase().as_str() {
                    "dx12" => {
                        backend = wgpu::Backends::DX12;
                        backend_label = "dx12";
                    }
                    "vulkan" => {
                        backend = wgpu::Backends::VULKAN;
                        backend_label = "vulkan";
                    }
                    other => return Err(format!("unsupported backend: {other}")),
                }
            }
            "--4k-only" => only_4k = true,
            _ => out_dir_arg = Some(PathBuf::from(arg)),
        }
    }
    let out_dir = out_dir_arg.unwrap_or_else(|| {
        let base = std::env::var_os("AETHER_EVIDENCE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/evidence")
            });
        if only_4k {
            base.join(format!("benchmarks-4k-{backend_label}"))
        } else {
            base.join("native-benchmarks")
        }
    });
    fs::create_dir_all(&out_dir).map_err(|e| format!("create out dir: {e}"))?;

    let studio_extents: &[(u32, u32)] = if only_4k {
        &[(3840, 2160)]
    } else {
        &[(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)]
    };
    let refs = ReferenceSet::load_workspace(env!("CARGO_MANIFEST_DIR"), "unreal_rendering.json")?;
    let contention = sample_gpu_contention();
    eprintln!("GPU contention guard: {}", contention.note);
    let mut studio_results = Vec::new();
    for &(w, h) in studio_extents {
        eprintln!("benchmarking Studio {w}x{h} ({backend_label})...");
        studio_results.push(bench_studio_resolution(&out_dir, backend, w, h)?);
    }

    let sponza_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../evidence/sponza-source/Sponza.gltf");
    let sponza_extents: &[(u32, u32)] = if only_4k {
        &[(3840, 2160)]
    } else {
        &[(1920, 1080), (3840, 2160)]
    };
    let mut sponza_results = Vec::new();
    if sponza_path.exists() {
        for &(w, h) in sponza_extents {
            eprintln!(
                "benchmarking Khronos Sponza (262k tris, 4 RT point lights) {w}x{h} ({backend_label})..."
            );
            sponza_results.push(bench_sponza_resolution(&out_dir, backend, &sponza_path, w, h)?);
        }
    }

    let (fg_w, fg_h) = if only_4k { (3840, 2160) } else { (1920, 1080) };
    eprintln!("benchmarking Aether Compute Multi-FrameGen 2x/4x at {fg_w}x{fg_h} ({backend_label})...");
    let framegen = bench_framegen(backend, fg_w, fg_h)?;
    let cpu_subsystems = if only_4k {
        json!(null)
    } else {
        eprintln!("benchmarking pure-Rust CPU AAA subsystems (physics, skinning, spatial audio, LOD)...");
        bench_cpu_subsystems()?
    };

    let summary = json!({
        "backend": backend_label,
        "only_4k": only_4k,
        "contention": contention.to_json(),
        "contended": contention.contended,
        "unreal_584_4k_reference": {
            "basis": "measured-vs-estimate",
            "note": "Unreal timings are unverified estimates (bench/reference/unreal_rendering.json), not measured by this benchmark; render quality is not matched.",
            "native_4k_p50_ms": refs.get("unreal_5_8_4.native_4k_p50_ms")?.to_json(),
            "tsr_50_4k_p50_ms": refs.get("unreal_5_8_4.tsr50_4k_p50_ms")?.to_json(),
        },
        "unreal_4k_comparisons": unreal_4k_comparisons(&studio_results, &refs)?,
        "studio": studio_results,
        "sponza_262k": sponza_results,
        "aether_framegen": framegen,
        "cpu_aaa_subsystems": cpu_subsystems,
    });
    let json_text = serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?;
    // A contended run is never recorded under the normal evidence name.
    let summary_name = if contention.contended {
        "summary.contended.json"
    } else {
        "summary.json"
    };
    fs::write(out_dir.join(summary_name), &json_text).map_err(|e| e.to_string())?;
    println!("{json_text}");
    Ok(())
}
