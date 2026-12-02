//! Multi-resolution hardware GPU benchmark suite for Aether Engine:
//! - Photoreal Studio 720p..4K (Native Raster, 4-ray RT GI, and 4K AetherSR Quality 67% / Performance 50% + RT Denoiser + RCAS)
//! - Khronos Sponza 262k (alpha-cutout + double-sided + 4 RT-shadowed atrium point lights): 1080p & 4K Native/AetherSR
//! - Aether Compute Multi-FrameGen (2x / 4x) live GPU pass benchmark at 1080p
//! Runs each configuration strictly sequentially with clean GPU session teardown between extents.

use aether_host::app::{AppConfig, NativeAgentSession};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

fn bench_studio_resolution(out_dir: &Path, width: u32, height: u32) -> Result<Value, String> {
    let mut session = NativeAgentSession::open(AppConfig {
        width,
        height,
        backend: wgpu::Backends::VULKAN,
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
    }

    Ok(entry)
}

fn bench_sponza_resolution(
    out_dir: &Path,
    sponza_path: &Path,
    width: u32,
    height: u32,
) -> Result<Value, String> {
    let mut session = NativeAgentSession::open(AppConfig {
        width,
        height,
        backend: wgpu::Backends::VULKAN,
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
    }

    Ok(entry)
}

fn bench_framegen_1080p() -> Result<Value, String> {
    let mut session = NativeAgentSession::open(AppConfig {
        width: 1920,
        height: 1080,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: true,
    })?;
    session.call("native_render_config", json!({ "studio_mode": true, "taa": true }))?;
    session.call("native_framegen_benchmark", json!({ "frames": 24 }))
}

fn main() -> Result<(), String> {
    let out_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\mikes\Projects\AetherEngine\evidence\native-benchmarks"));
    fs::create_dir_all(&out_dir).map_err(|e| format!("create out dir: {e}"))?;

    let mut studio_results = Vec::new();
    for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)] {
        eprintln!("benchmarking Studio {w}x{h}...");
        studio_results.push(bench_studio_resolution(&out_dir, w, h)?);
    }

    let sponza_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../evidence/sponza-source/Sponza.gltf");
    let mut sponza_results = Vec::new();
    if sponza_path.exists() {
        for (w, h) in [(1920, 1080), (3840, 2160)] {
            eprintln!("benchmarking Khronos Sponza (262k tris, 4 RT point lights) {w}x{h}...");
            sponza_results.push(bench_sponza_resolution(&out_dir, &sponza_path, w, h)?);
        }
    }

    eprintln!("benchmarking Aether Compute Multi-FrameGen 2x/4x at 1920x1080...");
    let framegen_1080p = bench_framegen_1080p()?;

    let summary = json!({
        "studio": studio_results,
        "sponza_262k": sponza_results,
        "aether_framegen_1080p": framegen_1080p,
    });
    let json_text = serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?;
    fs::write(out_dir.join("summary.json"), &json_text).map_err(|e| e.to_string())?;
    println!("{json_text}");
    Ok(())
}
