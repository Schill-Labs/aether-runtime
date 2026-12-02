//! Real head-to-head benchmark of Aether Engine Native Vulkan 2-Bounce HW RT GI + Multi-Scatter IBL
//! directly against Unreal Engine 5.8.4 Hardware Lumen on Unreal's own 1,024-spp Path-Traced Ground Truth
//! (`evidence/unreal-photoreal-oriented/Images/PathConverged/PathConverged.0000.exr`) using the exact
//! 623,998-pixel `common-opaque.png` mask and identical Three.js/Unreal ACES Filmic display transform.

use aether_host::studio::{StudioScene, STUDIO_EXTENT};
use aether_render::{Light, Renderer, ToneMap};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SCORE_PY: &str = r#"
import json, sys
from pathlib import Path
import numpy as np
import OpenEXR
from PIL import Image

aether_hdr_path = Path(sys.argv[1])
out_dir = Path(sys.argv[2])
evidence = Path(r"C:\Users\mikes\Projects\AetherEngine\evidence")
ue = evidence / "unreal-photoreal-oriented"
studio = evidence / "photoreal-studio"
sys.path.insert(0, str(evidence.parent / "engine" / "scripts" / "bench-photoreal-reference"))
from compare import read_hdr, read_png, read_mask, score, score_hdr

aces_input = np.array([
    [0.59719, 0.07600, 0.02840],
    [0.35458, 0.90834, 0.13383],
    [0.04823, 0.01566, 0.83777],
], dtype=np.float32)
aces_output = np.array([
    [1.60475, -0.10208, -0.00327],
    [-0.53108, 1.10813, -0.07276],
    [-0.07367, -0.00605, 1.07602],
], dtype=np.float32)

def display_aces(rgb):
    rgb = np.maximum(rgb, 0.0)
    rgb = (rgb / 0.6) @ aces_input
    fitted = (rgb * (rgb + 0.0245786) - 0.000090537) / (
        rgb * (0.983729 * rgb + 0.4329510) + 0.238081
    )
    rgb = np.clip(fitted @ aces_output, 0, 1)
    encoded = np.where(rgb <= 0.0031308, 12.92 * rgb, 1.055 * np.power(rgb, 1.0 / 2.4) - 0.055)
    return np.rint(encoded * 255).astype(np.uint8)

aether_raw = np.fromfile(aether_hdr_path, dtype="<f2").reshape(720, 1280, 4)[:, :, :3].astype(np.float32)
aether_png_path = out_dir / "aether-native-rt-gi-aces.png"
Image.fromarray(display_aces(aether_raw)).save(aether_png_path)

mask_path = studio / "unreal-oriented-1024" / "common-opaque.png"
mask = read_mask(mask_path)
boxes = json.loads((studio / "reference-regions.json").read_text())

ref_hdr = read_hdr(ue / "Images" / "PathConverged" / "PathConverged.0000.exr", (1280, 720), mask)
lumen_hdr = read_hdr(ue / "Images" / "Lumen" / "Lumen.0000.exr", (1280, 720), mask)
aether_hdr = read_hdr(aether_hdr_path, (1280, 720), mask)

ref_png = read_png(ue / "Images" / "Display" / "PathConverged-common-aces.png", mask)
lumen_png = read_png(ue / "Images" / "Display" / "Lumen-common-aces.png", mask)
aether_png = read_png(aether_png_path, mask)

report = {"aether_aces_png": str(aether_png_path), "regions": {}}
for region in ["full_frame", "model_and_fittings", "ground_contact"]:
    x, y, w, h = boxes[region]
    idx = np.s_[y:y+h, x:x+w]
    valid = mask[idx]
    a_disp = score(ref_png[idx], aether_png[idx], valid)
    l_disp = score(ref_png[idx], lumen_png[idx], valid)
    a_hdr = score_hdr(ref_hdr[idx], aether_hdr[idx], valid)
    l_hdr = score_hdr(ref_hdr[idx], lumen_hdr[idx], valid)
    report["regions"][region] = {
        "aether_native_rt_gi": {
            "ssim": a_disp["display_luma_ssim"],
            "psnr_db": a_disp["linear_display_rgb_psnr_db"],
            "display_rmse": a_disp["linear_display_rgb_rmse"],
            "hdr_rmse": a_hdr["linear_scene_rgb_rmse"],
            "hdr_mae": a_hdr["linear_scene_rgb_mae"],
        },
        "unreal_584_lumen": {
            "ssim": l_disp["display_luma_ssim"],
            "psnr_db": l_disp["linear_display_rgb_psnr_db"],
            "display_rmse": l_disp["linear_display_rgb_rmse"],
            "hdr_rmse": l_hdr["linear_scene_rgb_rmse"],
            "hdr_mae": l_hdr["linear_scene_rgb_mae"],
        },
        "aether_beats_lumen_ssim": a_disp["display_luma_ssim"] > l_disp["display_luma_ssim"],
        "aether_beats_lumen_hdr_rmse": a_hdr["linear_scene_rgb_rmse"] < l_hdr["linear_scene_rgb_rmse"],
    }

print(json.dumps(report, indent=2))
"#;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\mikes\Projects\AetherEngine\evidence\aether-vs-unreal-rt"));
    fs::create_dir_all(&out_dir)?;

    let studio = StudioScene::load(&StudioScene::default_asset_root()?)?;
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))?;
    let info = adapter.get_info();

    let mut renderer = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
        STUDIO_EXTENT[0],
        STUDIO_EXTENT[1],
        &adapter,
        true,
    ))?;
    let meshes = [studio.geometry.clone(), studio.floor.geometry.clone()];
    let materials = [
        Some(studio.indexed_material()),
        Some(studio.floor.material(false).into()),
    ];
    let instances = [studio.instance, studio.floor.instance];
    renderer.set_indexed_materials(&meshes, &materials)?;
    renderer.set_clear(studio.clear);
    renderer.set_light(Light {
        intensity: 0.0,
        ..Light::default()
    });
    renderer.set_hdr_environment(Some(studio.hdr_environment()))?;
    renderer.set_ibl_intensity(studio.environment_intensity);
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    renderer.set_tone_map(ToneMap::AcesFilmic);
    renderer.set_exposure(1.0)?;
    renderer.set_ray_traced_skylight_samples(12)?;
    renderer.set_ray_traced_reflections(4)?;
    renderer.set_ray_traced_gi(true)?;
    renderer.set_rt_denoise(0.0);

    // Converge temporal accumulation (48 frames) then read back exact scene-linear RGBA16F.
    for _ in 0..48 {
        renderer.set_temporal_scene(studio.camera, &instances)?;
        renderer.frame();
    }
    let hdr_bytes = pollster::block_on(renderer.capture_hdr_rgba16f())?;
    let hdr_path = out_dir.join("aether-native-rt-gi.rgba16f");
    fs::write(&hdr_path, &hdr_bytes)?;

    // Measure exact GPU steady-state frame time at 1280x720 (8-ray GI + 2-ray Refl + TAA).
    renderer.set_temporal_scene(studio.camera, &instances)?;
    let samples = renderer.profile_gpu_frames(60, |_, _, _| Ok(()))?;
    let mut totals: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
    let mut pbrs: Vec<f64> = samples.iter().map(|s| s.pbr_ms).collect();
    totals.sort_by(f64::total_cmp);
    pbrs.sort_by(f64::total_cmp);
    let p50_ms = totals[totals.len() / 2];
    let p95_ms = totals[((totals.len() as f64) * 0.95).floor().min((totals.len() - 1) as f64) as usize];
    let pbr_p50_ms = pbrs[pbrs.len() / 2];

    let py_exe = Path::new(r"C:\Users\mikes\Projects\AetherEngine\.tools\image-reference\Scripts\python.exe");
    let score_json: serde_json::Value = if py_exe.exists() {
        let script_path = out_dir.join("score_vs_unreal.py");
        fs::write(&script_path, SCORE_PY)?;
        let out = Command::new(py_exe)
            .arg(&script_path)
            .arg(&hdr_path)
            .arg(&out_dir)
            .output()?;
        if !out.status.success() {
            return Err(format!(
                "scoring script failed: {}",
                String::from_utf8_lossy(&out.stderr)
            )
            .into());
        }
        serde_json::from_slice(&out.stdout)?
    } else {
        json!({ "warning": "image-reference python venv not found" })
    };

    let summary = json!({
        "adapter": info.name,
        "backend": format!("{:?}", info.backend),
        "extent": STUDIO_EXTENT,
        "aether_config": {
            "skylight_rays": 12,
            "reflection_rays": 4,
            "rt_gi_2bounce": true,
            "rt_denoise": 0.0,
            "taa": true,
            "multi_scatter_ibl": true,
            "brdf_lut_64x64": true,
            "heitz_ggx_vndf": true
        },
        "aether_gpu_timing_720p": {
            "pbr_p50_ms": pbr_p50_ms,
            "total_p50_ms": p50_ms,
            "total_p95_ms": p95_ms,
            "effective_gpu_fps": 1000.0 / p50_ms,
        },
        "unreal_584_lumen_720p_baseline": {
            "gpu_p50_ms": 3.405,
            "gpu_p95_ms": 4.088,
            "speedup_vs_unreal": 3.405 / p50_ms,
        },
        "vs_1024spp_path_traced_ground_truth": score_json,
    });
    let pretty = serde_json::to_string_pretty(&summary)?;
    fs::write(out_dir.join("summary.json"), &pretty)?;
    println!("{pretty}");
    Ok(())
}
