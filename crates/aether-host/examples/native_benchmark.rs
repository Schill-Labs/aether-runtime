//! Multi-resolution hardware GPU benchmark suite for Aether Engine (Studio 720p..4K & Khronos Sponza 262k).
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

    // 2. HW RT (4-ray skylight GI + 1-ray RT reflections + TAA + ACES)
    session.call(
        "native_render_config",
        json!({
            "skylight_samples": 4,
            "reflection_samples": 1,
            "rt_gi": true,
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

    Ok(json!({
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
    }))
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
        "native_import_asset",
        json!({
            "path": sponza_path.display().to_string(),
            "convention": "gltf",
            "max_texture_dim": 2048
        }),
    )?;

    // 1. Raster + TAA + ACES
    session.call(
        "native_render_config",
        json!({
            "taa": true,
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

    // 2. HW RT (2-ray skylight GI + 1-ray RT reflections + TAA + ACES)
    session.call(
        "native_render_config",
        json!({
            "skylight_samples": 2,
            "reflection_samples": 1,
            "rt_gi": true,
            "tone_map": "aces",
            "exposure": 1.0,
            "reset_history": true
        }),
    )?;
    let rt_prof = session.call("native_profile_gpu", json!({ "warmup": 12, "frames": 48 }))?;
    let rt_png = out_dir.join(format!("sponza_{width}x{height}_rt_gi.png"));
    let rt_cap = session.call(
        "native_capture_png",
        json!({ "frames": 4, "path": rt_png.display().to_string() }),
    )?;

    Ok(json!({
        "extent": [width, height],
        "triangles": import_info["imported"]["triangles"],
        "parts": import_info["imported"]["parts"],
        "uploaded_maps": import_info["uploaded_maps"],
        "raster_taa_aces": {
            "profile": raster_prof,
            "quality": raster_cap["quality"],
            "png": raster_png.display().to_string(),
        },
        "hw_rt_gi_2ray_taa_aces": {
            "profile": rt_prof,
            "quality": rt_cap["quality"],
            "png": rt_png.display().to_string(),
        }
    }))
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
        for (w, h) in [(1280, 720), (1920, 1080)] {
            eprintln!("benchmarking Khronos Sponza (262k tris) {w}x{h}...");
            sponza_results.push(bench_sponza_resolution(&out_dir, &sponza_path, w, h)?);
        }
    }

    let summary = json!({
        "studio": studio_results,
        "sponza_262k": sponza_results,
    });
    let json_text = serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?;
    fs::write(out_dir.join("summary.json"), &json_text).map_err(|e| e.to_string())?;
    println!("{json_text}");
    Ok(())
}
