//! Real head-to-head benchmark of Aether Engine Native Vulkan Unbiased 2-Bounce HW RT GI +
//! Heitz 2018 GGX VNDF Specular Path Tracing + Salvi Variance-Clipped Progressive TAA directly
//! against Unreal Engine 5.8.4 Hardware Lumen on Unreal's own 1,024-spp Path-Traced Ground Truth
//! across BOTH the original Studio camera (`evidence/unreal-photoreal-oriented`) AND the
//! 60°-rotated holdout camera (`evidence/photoreal-studio/holdout-azimuth-plus60`).

use aether_core::bench_support::{
    current_machine_label, sample_gpu_contention, Comparison, Direction, ReferenceSet,
};
use aether_host::studio::{StudioScene, STUDIO_EXTENT};
use aether_render::{Camera, Light, Renderer, ToneMap};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const SCORE_PY: &str = r#"
import json, os, sys
from pathlib import Path
import numpy as np
import OpenEXR
from PIL import Image

aether_orig_path = Path(sys.argv[1])
aether_orig_vig_path = Path(sys.argv[2])
aether_hold_path = Path(sys.argv[3])
aether_hold_vig_path = Path(sys.argv[4])
out_dir = Path(sys.argv[5])
evidence = Path(os.environ.get("AETHER_EVIDENCE_DIR", str(out_dir.parent)))
ue = evidence / "unreal-photoreal-oriented"
studio = evidence / "photoreal-studio"
hold_ue = studio / "holdout-azimuth-plus60" / "Unreal"
bench_ref_dir = os.environ.get("AETHER_BENCH_REF_DIR") or str(Path.cwd() / "scripts" / "bench-photoreal-reference")
sys.path.insert(0, bench_ref_dir)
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

def pack_metrics(ref_png, cand_png, ref_hdr, cand_hdr, valid):
    d = score(ref_png, cand_png, valid)
    h = score_hdr(ref_hdr, cand_hdr, valid)
    return {
        "ssim": d["display_luma_ssim"],
        "psnr_db": d["linear_display_rgb_psnr_db"],
        "display_rmse": d["linear_display_rgb_rmse"],
        "hdr_rmse": h["linear_scene_rgb_rmse"],
        "hdr_mae": h["linear_scene_rgb_mae"],
        "hdr_p99": h["linear_scene_rgb_p99_absolute_error"],
        "pixels_above_one": h["candidate_pixels_above_one"],
    }

# 1. Original Studio Camera (both unvignetted 0.0 and CineCamera-matched 0.4)
aether_raw_unvig = np.fromfile(aether_orig_path, dtype="<f2").reshape(720, 1280, 4)[:, :, :3].astype(np.float32)
aether_unvig_png_path = out_dir / "aether-native-rt-gi-unvignetted-aces.png"
Image.fromarray(display_aces(aether_raw_unvig)).save(aether_unvig_png_path)

aether_raw = np.fromfile(aether_orig_vig_path, dtype="<f2").reshape(720, 1280, 4)[:, :, :3].astype(np.float32)
aether_png_path = out_dir / "aether-native-rt-gi-aces.png"
Image.fromarray(display_aces(aether_raw)).save(aether_png_path)

mask = read_mask(studio / "unreal-oriented-1024" / "common-opaque.png")
boxes = json.loads((studio / "reference-regions.json").read_text())
boxes["unvignetted_center_50pct"] = [320, 180, 640, 360]

ref_hdr = read_hdr(ue / "Images" / "PathConverged" / "PathConverged.0000.exr", (1280, 720), mask)
lumen_hdr = read_hdr(ue / "Images" / "Lumen" / "Lumen.0000.exr", (1280, 720), mask)
aether_hdr_unvig = read_hdr(aether_orig_path, (1280, 720), mask)
aether_hdr = read_hdr(aether_orig_vig_path, (1280, 720), mask)

ref_png = read_png(ue / "Images" / "Display" / "PathConverged-common-aces.png", mask)
lumen_png = read_png(ue / "Images" / "Display" / "Lumen-common-aces.png", mask)
aether_png_unvig = read_png(aether_unvig_png_path, mask)
aether_png = read_png(aether_png_path, mask)

report = {
    "aether_aces_png": str(aether_png_path),
    "aether_unvignetted_aces_png": str(aether_unvig_png_path),
    "original_camera_regions_cinecamera_matched": {},
    "original_camera_regions_unvignetted": {},
}
for region in ["full_frame", "model_and_fittings", "ground_contact", "unvignetted_center_50pct"]:
    x, y, w, h = boxes[region]
    idx = np.s_[y:y+h, x:x+w]
    valid = mask[idx]
    a_m = pack_metrics(ref_png[idx], aether_png[idx], ref_hdr[idx], aether_hdr[idx], valid)
    a_u = pack_metrics(ref_png[idx], aether_png_unvig[idx], ref_hdr[idx], aether_hdr_unvig[idx], valid)
    l_m = pack_metrics(ref_png[idx], lumen_png[idx], ref_hdr[idx], lumen_hdr[idx], valid)
    report["original_camera_regions_cinecamera_matched"][region] = {
        "aether_native_rt_gi": a_m,
        "unreal_584_lumen": l_m,
        "aether_beats_lumen_ssim": a_m["ssim"] > l_m["ssim"],
        "aether_beats_lumen_hdr_rmse": a_m["hdr_rmse"] < l_m["hdr_rmse"],
        "hdr_rmse_pct_vs_lumen": (a_m["hdr_rmse"] - l_m["hdr_rmse"]) / l_m["hdr_rmse"] * 100.0,
    }
    report["original_camera_regions_unvignetted"][region] = {
        "aether_native_rt_gi": a_u,
        "unreal_584_lumen": l_m,
        "aether_beats_lumen_ssim": a_u["ssim"] > l_m["ssim"],
        "aether_beats_lumen_hdr_rmse": a_u["hdr_rmse"] < l_m["hdr_rmse"],
        "hdr_rmse_pct_vs_lumen": (a_u["hdr_rmse"] - l_m["hdr_rmse"]) / l_m["hdr_rmse"] * 100.0,
    }

# 2. 60-degree Rotated Holdout Camera
hold_ref_exr = hold_ue / "Images" / "PathConverged" / "PathConverged.0000.exr"
hold_lum_exr = hold_ue / "Images" / "Lumen" / "Lumen.0000.exr"
if hold_ref_exr.exists() and hold_lum_exr.exists() and aether_hold_path.exists():
    hold_raw_unvig = np.fromfile(aether_hold_path, dtype="<f2").reshape(720, 1280, 4)[:, :, :3].astype(np.float32)
    hold_unvig_png_path = out_dir / "aether-holdout-plus60-unvignetted-aces.png"
    Image.fromarray(display_aces(hold_raw_unvig)).save(hold_unvig_png_path)

    hold_raw = np.fromfile(aether_hold_vig_path, dtype="<f2").reshape(720, 1280, 4)[:, :, :3].astype(np.float32)
    hold_png_path = out_dir / "aether-holdout-plus60-aces.png"
    Image.fromarray(display_aces(hold_raw)).save(hold_png_path)

    with OpenEXR.File(str(hold_ref_exr), separate_channels=True) as exr_f:
        ch = exr_f.channels()
        h_mask = ch["A"].pixels == 1.0
    with OpenEXR.File(str(hold_lum_exr), separate_channels=True) as exr_f:
        ch = exr_f.channels()
        h_mask = h_mask & (ch["A"].pixels == 1.0)
    h_ref_hdr = read_hdr(hold_ref_exr, (1280, 720), h_mask)
    h_lum_hdr = read_hdr(hold_lum_exr, (1280, 720), h_mask)
    h_aet_unvig_hdr = read_hdr(aether_hold_path, (1280, 720), h_mask)
    h_aet_hdr = read_hdr(aether_hold_vig_path, (1280, 720), h_mask)

    h_ref_png = display_aces(h_ref_hdr).astype(np.float32) / 255.0
    h_lum_png = display_aces(h_lum_hdr).astype(np.float32) / 255.0
    h_aet_unvig_png = read_png(hold_unvig_png_path, h_mask)
    h_aet_png = read_png(hold_png_path, h_mask)

    a_h = pack_metrics(h_ref_png, h_aet_png, h_ref_hdr, h_aet_hdr, h_mask)
    a_hu = pack_metrics(h_ref_png, h_aet_unvig_png, h_ref_hdr, h_aet_unvig_hdr, h_mask)
    l_h = pack_metrics(h_ref_png, h_lum_png, h_ref_hdr, h_lum_hdr, h_mask)
    report["holdout_plus60_camera_cinecamera_matched"] = {
        "aether_aces_png": str(hold_png_path),
        "opaque_pixels": int(h_mask.sum()),
        "aether_native_rt_gi": a_h,
        "unreal_584_lumen": l_h,
        "aether_beats_lumen_ssim": a_h["ssim"] > l_h["ssim"],
        "aether_beats_lumen_hdr_rmse": a_h["hdr_rmse"] < l_h["hdr_rmse"],
        "hdr_rmse_pct_vs_lumen": (a_h["hdr_rmse"] - l_h["hdr_rmse"]) / l_h["hdr_rmse"] * 100.0,
    }
    report["holdout_plus60_camera_unvignetted"] = {
        "aether_aces_png": str(hold_unvig_png_path),
        "opaque_pixels": int(h_mask.sum()),
        "aether_native_rt_gi": a_hu,
        "unreal_584_lumen": l_h,
        "aether_beats_lumen_ssim": a_hu["ssim"] > l_h["ssim"],
        "aether_beats_lumen_hdr_rmse": a_hu["hdr_rmse"] < l_h["hdr_rmse"],
        "hdr_rmse_pct_vs_lumen": (a_hu["hdr_rmse"] - l_h["hdr_rmse"]) / l_h["hdr_rmse"] * 100.0,
    }

print(json.dumps(report, indent=2))
"#;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut backend = wgpu::Backends::DX12;
    let mut out_dir_arg: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--backend" => {
                let val = args.next().ok_or("expected dx12 or vulkan after --backend")?;
                backend = match val.to_ascii_lowercase().as_str() {
                    "dx12" => wgpu::Backends::DX12,
                    "vulkan" => wgpu::Backends::VULKAN,
                    other => return Err(format!("unsupported backend: {other}").into()),
                };
            }
            _ => out_dir_arg = Some(PathBuf::from(arg)),
        }
    }
    let out_dir = out_dir_arg.unwrap_or_else(|| {
        let base = std::env::var_os("AETHER_EVIDENCE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/evidence")
            });
        if backend == wgpu::Backends::DX12 {
            base.join("aether-vs-unreal-rt-dx12")
        } else {
            base.join("aether-vs-unreal-rt")
        }
    });
    fs::create_dir_all(&out_dir)?;

    let refs = ReferenceSet::load_workspace(env!("CARGO_MANIFEST_DIR"), "unreal_rendering.json")?;
    let unreal_p50 = refs.get("unreal_5_8_4.lumen_720p_gpu_p50_ms")?.clone();
    let unreal_p95 = refs.get("unreal_5_8_4.lumen_720p_gpu_p95_ms")?.clone();
    let contention = sample_gpu_contention();
    eprintln!("GPU contention guard: {}", contention.note);

    let studio = StudioScene::load(&StudioScene::default_asset_root()?)?;
    let instance = wgpu::Instance::new(aether_render::preferred_instance_descriptor(backend));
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
    renderer.set_ray_traced_reflections(6)?;
    renderer.set_ray_traced_gi(true)?;
    renderer.set_rt_denoise(0.35);

    // 1. Original camera: converge 96 progressive frames, capture both unvignetted (0.0) and CineCamera-matched (0.4).
    renderer.set_vignette_intensity(0.0);
    for _ in 0..96 {
        renderer.set_temporal_scene(studio.camera, &instances)?;
        renderer.frame();
    }
    let hdr_bytes = pollster::block_on(renderer.capture_hdr_rgba16f())?;
    let hdr_path = out_dir.join("aether-native-rt-gi-unvignetted.rgba16f");
    fs::write(&hdr_path, &hdr_bytes)?;
    renderer.set_vignette_intensity(0.4);
    let hdr_vig_bytes = pollster::block_on(renderer.capture_hdr_rgba16f())?;
    let hdr_vig_path = out_dir.join("aether-native-rt-gi.rgba16f");
    fs::write(&hdr_vig_path, &hdr_vig_bytes)?;

    // Measure exact GPU steady-state frame time at 1280x720.
    renderer.set_temporal_scene(studio.camera, &instances)?;
    let samples = renderer.profile_gpu_frames(60, |_, _, _| Ok(()))?;
    let mut totals: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
    let mut pbrs: Vec<f64> = samples.iter().map(|s| s.pbr_ms).collect();
    totals.sort_by(f64::total_cmp);
    pbrs.sort_by(f64::total_cmp);
    let p50_ms = totals[totals.len() / 2];
    let p95_ms = totals[((totals.len() as f64) * 0.95).floor().min((totals.len() - 1) as f64) as usize];
    let pbr_p50_ms = pbrs[pbrs.len() / 2];

    // 2. 60-degree rotated holdout camera (exact Unreal contract pose).
    let holdout_camera = Camera {
        eye: [4.7847234, 2.16, 0.06046208],
        target: [0.12, 1.52, 0.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 40.0,
        znear: 0.1,
        zfar: 400.0,
    };
    renderer.set_vignette_intensity(0.0);
    renderer.reset_temporal_history();
    for _ in 0..96 {
        renderer.set_temporal_scene(holdout_camera, &instances)?;
        renderer.frame();
    }
    let hold_hdr_bytes = pollster::block_on(renderer.capture_hdr_rgba16f())?;
    let hold_hdr_path = out_dir.join("aether-holdout-plus60-unvignetted.rgba16f");
    fs::write(&hold_hdr_path, &hold_hdr_bytes)?;
    renderer.set_vignette_intensity(0.4);
    let hold_hdr_vig_bytes = pollster::block_on(renderer.capture_hdr_rgba16f())?;
    let hold_hdr_vig_path = out_dir.join("aether-holdout-plus60.rgba16f");
    fs::write(&hold_hdr_vig_path, &hold_hdr_vig_bytes)?;

    let py_exe_buf = std::env::var_os("AETHER_IMAGE_REF_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../.tools/image-reference/Scripts/python.exe")
        });
    let py_exe = py_exe_buf.as_path();
    let score_json: serde_json::Value = if py_exe.exists() {
        let script_path = out_dir.join("score_vs_unreal.py");
        fs::write(&script_path, SCORE_PY)?;
        let out = Command::new(py_exe)
            .arg(&script_path)
            .arg(&hdr_path)
            .arg(&hdr_vig_path)
            .arg(&hold_hdr_path)
            .arg(&hold_hdr_vig_path)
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

    let unreal_cmp = Comparison::new(
        "studio 720p parity RT vs Unreal HW Lumen",
        p50_ms,
        &unreal_p50,
        Direction::LowerIsBetter,
        current_machine_label().as_deref(),
    );
    eprintln!("{}", unreal_cmp.headline());
    let summary = json!({
        "adapter": info.name,
        "backend": format!("{:?}", info.backend),
        "extent": STUDIO_EXTENT,
        "aether_config": {
            "skylight_rays": 12,
            "reflection_rays": 6,
            "rt_gi_2bounce_additive_cv": true,
            "direct_heitz_ggx_vndf": true,
            "specular_additive_cv": true,
            "pcg3d_uncorrelated_hash": true,
            "salvi_progressive_taa": true,
            "brdf_lut_height_correlated_smith": true,
            "rt_denoise": 0.35
        },
        "aether_gpu_timing_720p": {
            "pbr_p50_ms": pbr_p50_ms,
            "total_p50_ms": p50_ms,
            "total_p95_ms": p95_ms,
            "effective_gpu_fps": 1000.0 / p50_ms,
        },
        "contention": contention.to_json(),
        "contended": contention.contended,
        "unreal_584_lumen_720p_reference": {
            "basis": "measured-vs-estimate",
            "note": "Unreal timings are unverified estimates (bench/reference/unreal_rendering.json); not measured by this benchmark.",
            "gpu_p50_ms": unreal_p50.to_json(),
            "gpu_p95_ms": unreal_p95.to_json(),
            "comparison_p50": unreal_cmp.to_json(),
        },
        "vs_1024spp_path_traced_ground_truth": score_json,
    });
    let pretty = serde_json::to_string_pretty(&summary)?;
    // A contended run is never recorded under the normal evidence name.
    let summary_name = if contention.contended {
        "summary.contended.json"
    } else {
        "summary.json"
    };
    fs::write(out_dir.join(summary_name), &pretty)?;
    println!("{pretty}");
    Ok(())
}
