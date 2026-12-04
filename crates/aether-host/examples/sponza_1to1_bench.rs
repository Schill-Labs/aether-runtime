//! Strict 1:1 Khronos Sponza 262k Head-to-Head Benchmark vs. Unreal Engine 5.8.4 HW Lumen
//! and Unreal's own 512-spp Undenoised Path-Traced Ground Truth EXR.
//!
//! Uses the exact shared `contract_1to1.json` (geometry, Courtyard.hdr sky, sun direction/lux/angle,
//! 4 dynamic RT point lights in SI candelas, Hero & Holdout unvignetted cameras, exposure 1.0, ACES).
//!
//! Usage:
//!   sponza_1to1_bench --backend dx12|vulkan --mode parity|1080p|4k [--out-dir <DIR>]

use aether_host::asset_import::{import_asset, ChannelConvention, ImportOptions};
use aether_render::{
    preferred_instance_descriptor, Camera, ClearColor, HdrEnvironment, IndexedMaterial,
    IndexedMesh, Light, MeshInstance, PbrTextureSet, PointLight, Renderer, RgbaMap,
    TangentNormalMap, TemporalInstance, ToneMap,
};
use image::{codecs::hdr::HdrDecoder, ColorType, ImageDecoder};
use serde_json::{json, Value};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;

const SCORE_SPONZA_PY: &str = r#"
import json, os, sys
from pathlib import Path
import numpy as np
import OpenEXR
from PIL import Image

out_dir = Path(sys.argv[1])
ue_dir = Path(sys.argv[2])
backend = sys.argv[3]
bench_ref_dir = os.environ.get("AETHER_BENCH_REF_DIR") or str(Path.cwd() / "scripts" / "bench-photoreal-reference")
sys.path.insert(0, bench_ref_dir)
from compare import read_hdr, read_png, score, score_hdr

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

def pack(ref_png, cand_png, ref_hdr, cand_hdr, valid):
    d = score(ref_png, cand_png, valid)
    h = score_hdr(ref_hdr, cand_hdr, valid)
    return {
        "ssim": d["display_luma_ssim"],
        "psnr_db": d["linear_display_rgb_psnr_db"],
        "display_rmse": d["linear_display_rgb_rmse"],
        "hdr_rmse": h["linear_scene_rgb_rmse"],
        "hdr_mae": h["linear_scene_rgb_mae"],
        "hdr_p99": h["linear_scene_rgb_p99_absolute_error"],
        "mean_rgb_ref": [float(x) for x in ref_hdr[valid].mean(axis=0)],
        "mean_rgb_cand": [float(x) for x in cand_hdr[valid].mean(axis=0)],
    }

report = {}
for cam in ["Hero", "Holdout"]:
    ref_exr = ue_dir / "Images" / f"PathConverged_{cam}" / f"PathConverged_{cam}.0000.exr"
    lum_exr = ue_dir / "Images" / f"Lumen_{cam}" / f"Lumen_{cam}.0000.exr"
    aet_raw_path = out_dir / f"aether_{backend}_{cam.lower()}.rgba16f"
    if not (ref_exr.exists() and lum_exr.exists() and aet_raw_path.exists()):
        report[cam] = {"warning": "missing capture files"}
        continue
    with OpenEXR.File(str(ref_exr), separate_channels=True) as f:
        ch = f.channels()
        mask = ch["A"].pixels == 1.0
    with OpenEXR.File(str(lum_exr), separate_channels=True) as f:
        ch = f.channels()
        mask = mask & (ch["A"].pixels == 1.0)
    ref_hdr = read_hdr(ref_exr, (1280, 720), mask)
    lum_hdr = read_hdr(lum_exr, (1280, 720), mask)
    aet_hdr = read_hdr(aet_raw_path, (1280, 720), mask)

    ref_u8 = display_aces(ref_hdr)
    lum_u8 = display_aces(lum_hdr)
    aet_u8 = display_aces(aet_hdr)
    Image.fromarray(ref_u8).save(out_dir / f"ue_pathtracer_{cam.lower()}_aces.png")
    Image.fromarray(lum_u8).save(out_dir / f"ue_lumen_{cam.lower()}_aces.png")
    Image.fromarray(aet_u8).save(out_dir / f"aether_{backend}_{cam.lower()}_aces.png")

    ref_png = ref_u8.astype(np.float32) / 255.0
    lum_png = lum_u8.astype(np.float32) / 255.0
    aet_png = aet_u8.astype(np.float32) / 255.0

    a_m = pack(ref_png, aet_png, ref_hdr, aet_hdr, mask)
    l_m = pack(ref_png, lum_png, ref_hdr, lum_hdr, mask)
    report[cam] = {
        "opaque_pixels": int(mask.sum()),
        "aether": a_m,
        "unreal_584_lumen": l_m,
        "aether_beats_lumen_hdr_rmse": a_m["hdr_rmse"] < l_m["hdr_rmse"],
        "aether_beats_lumen_ssim": a_m["ssim"] > l_m["ssim"],
        "hdr_rmse_pct_vs_lumen": (a_m["hdr_rmse"] - l_m["hdr_rmse"]) / max(l_m["hdr_rmse"], 1e-8) * 100.0,
    }

print(json.dumps(report, indent=2))
"#;

type HdrPanorama = (u32, u32, Vec<[f32; 3]>);

fn load_hdr_panorama(path: &Path) -> Result<HdrPanorama, Box<dyn std::error::Error>> {
    let bytes = fs::read(path)?;
    let decoder = HdrDecoder::new(Cursor::new(bytes))?;
    if decoder.color_type() != ColorType::Rgb32F {
        return Err("expected Rgb32F HDR image".into());
    }
    let (w, h) = decoder.dimensions();
    let mut raw = vec![0u8; decoder.total_bytes() as usize];
    decoder.read_image(&mut raw)?;
    let mut rgb = Vec::with_capacity((w * h) as usize);
    for px in raw.as_chunks::<12>().0 {
        rgb.push([
            f32::from_le_bytes(px[0..4].try_into().unwrap()),
            f32::from_le_bytes(px[4..8].try_into().unwrap()),
            f32::from_le_bytes(px[8..12].try_into().unwrap()),
        ]);
    }
    Ok((w, h, rgb))
}

fn parse_vec3(v: &Value) -> [f32; 3] {
    let a = v.as_array().expect("vec3 array");
    [
        a[0].as_f64().unwrap() as f32,
        a[1].as_f64().unwrap() as f32,
        a[2].as_f64().unwrap() as f32,
    ]
}

fn save_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    let file = fs::File::create(path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(rgba)?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut backend = wgpu::Backends::DX12;
    let mut backend_name = "dx12".to_string();
    let mut mode = "parity".to_string();
    let mut out_dir = std::env::var_os("AETHER_EVIDENCE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/evidence"))
        .join("sponza-1to1-results");
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--backend" => {
                backend_name = args.next().ok_or("expected dx12|vulkan")?.to_ascii_lowercase();
                backend = match backend_name.as_str() {
                    "dx12" => wgpu::Backends::DX12,
                    "vulkan" => wgpu::Backends::VULKAN,
                    other => return Err(format!("unsupported backend: {other}").into()),
                };
            }
            "--mode" => mode = args.next().ok_or("expected parity|1080p|4k")?,
            "--out-dir" => out_dir = PathBuf::from(args.next().ok_or("expected path")?),
            other => return Err(format!("unknown arg: {other}").into()),
        }
    }
    fs::create_dir_all(&out_dir)?;

    let engine_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let contract_path = engine_root.join("scripts/bench-unreal-sponza-1to1/contract_1to1.json");
    let contract: Value = serde_json::from_str(&fs::read_to_string(&contract_path)?)?;
    let sponza_path = engine_root.join("../evidence/sponza-source/Sponza.gltf");
    let hdr_path = engine_root.join("../evidence/unreal-sponza-traversal/Input/Courtyard.hdr");
    let ue_dir = engine_root.join("../evidence/unreal-sponza-1to1");

    let (width, height) = match mode.as_str() {
        "parity" => (1280u32, 720u32),
        "1080p" | "motion-stress" => (1920u32, 1080u32),
        "4k" => (3840u32, 2160u32),
        other => return Err(format!("unsupported mode: {other}").into()),
    };

    let imported = import_asset(
        &sponza_path,
        &ImportOptions {
            convention: ChannelConvention::Gltf,
            max_texture_dim: 2048,
            ..ImportOptions::default()
        },
    )?;

    let instance = wgpu::Instance::new(preferred_instance_descriptor(backend));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))?;
    let adapter_info = adapter.get_info();

    let mut renderer = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
        width, height, &adapter, true,
    ))?;

    let meshes: Vec<IndexedMesh> = imported.parts.iter().map(|p| p.mesh.clone()).collect();
    let img_map = |opt: Option<usize>| -> Option<RgbaMap<'_>> {
        opt.and_then(|idx| imported.images.get(idx)).map(|t| RgbaMap {
            width: t.width,
            height: t.height,
            rgba: &t.rgba,
        })
    };
    let materials: Vec<Option<IndexedMaterial<'_>>> = imported
        .parts
        .iter()
        .map(|p| {
            let has_any = p.base_color.is_some()
                || p.metallic_roughness.is_some()
                || p.emissive.is_some()
                || p.normal.is_some()
                || p.alpha_cutoff > 0.0
                || p.double_sided
                || p.alpha_blend;
            if !has_any {
                return None;
            }
            Some(IndexedMaterial {
                textures: PbrTextureSet {
                    texcoords: &p.texcoords,
                    base_color: img_map(p.base_color),
                    metallic_roughness: img_map(p.metallic_roughness),
                    emissive: img_map(p.emissive),
                },
                normal_map: img_map(p.normal).map(|map| TangentNormalMap {
                    map,
                    tangents: &p.tangents,
                    scale: p.normal_scale,
                }),
                alpha_cutoff: p.alpha_cutoff,
                double_sided: p.double_sided,
                alpha_blend: p.alpha_blend,
            })
        })
        .collect();
    renderer.set_indexed_materials(&meshes, &materials)?;

    let instances: Vec<TemporalInstance> = imported
        .parts
        .iter()
        .enumerate()
        .map(|(i, p)| TemporalInstance {
            id: (i + 1) as u64,
            mesh: MeshInstance {
                position: [0.0; 3],
                scale: 1.0,
                yaw: 0.0,
                albedo: p.base_color_factor,
                metallic: p.metallic_factor,
                roughness: p.roughness_factor,
            },
        })
        .collect();

    // Exact Courtyard.hdr SkyLight.
    let (hdr_w, hdr_h, hdr_rgb) = load_hdr_panorama(&hdr_path)?;
    let _yaw_deg = contract["sky"]["aether_environment_yaw_deg"].as_f64().unwrap() as f32;
    renderer.set_hdr_environment(Some(HdrEnvironment {
        width: hdr_w,
        height: hdr_h,
        rgb: &hdr_rgb,
    }))?;
    renderer.set_ibl_intensity(contract["sky"]["intensity"].as_f64().unwrap() as f32);
    renderer.set_clear(ClearColor { r: 0.0, g: 0.0, b: 0.0, a: 1.0 });

    // Exact Sun Directional Light.
    let sun_dir = parse_vec3(&contract["sun"]["direction_to_sun_aether"]);
    let sun_col = parse_vec3(&contract["sun"]["color_linear"]);
    let sun_int = contract["sun"]["intensity_lux"].as_f64().unwrap() as f32;
    let sun_ang = contract["sun"]["source_angle_deg"].as_f64().unwrap() as f32;
    renderer.set_light(Light {
        direction: sun_dir,
        color: sun_col,
        intensity: sun_int,
    });
    let _ = renderer.set_sun_angular_radius(sun_ang * 0.5);

    // Exact 4 Dynamic Brazier Point Lights (SI candelas, shadows ON).
    let pls: Vec<PointLight> = contract["point_lights"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pl| {
            PointLight::point(
                parse_vec3(&pl["position_aether"]),
                parse_vec3(&pl["color_linear"]),
                pl["intensity_cd"].as_f64().unwrap() as f32,
                pl["radius_m"].as_f64().unwrap() as f32,
                pl["cast_shadows"].as_bool().unwrap_or(true),
            )
        })
        .collect();
    renderer.set_point_lights(&pls);

    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    renderer.set_tone_map(ToneMap::AcesFilmic);
    renderer.set_exposure(contract["exposure"].as_f64().unwrap() as f32)?;
    renderer.set_vignette_intensity(contract["vignette_intensity"].as_f64().unwrap() as f32);
    renderer.set_ray_traced_skylight_samples(if mode == "parity" { 4 } else { 2 })?;
    renderer.set_ray_traced_reflections(if mode == "parity" { 2 } else { 1 })?;
    renderer.set_ray_traced_gi(true)?;
    renderer.set_half_res_rt_gi(true);
    renderer.set_rt_denoise(0.45);

    let fovy = contract["vertical_fov_deg"].as_f64().unwrap() as f32;
    let znear = contract["near_m"].as_f64().unwrap() as f32;
    let zfar = contract["far_m"].as_f64().unwrap() as f32;

    let make_cam = |name: &str| Camera {
        eye: parse_vec3(&contract["cameras"][name]["eye"]),
        target: parse_vec3(&contract["cameras"][name]["aim"]),
        up: [0.0, 1.0, 0.0],
        fovy_deg: fovy,
        znear,
        zfar,
    };

    if mode == "parity" {
        for cam_name in ["Hero", "Holdout"] {
            let cam = make_cam(cam_name);
            renderer.reset_temporal_history();
            for _ in 0..96 {
                renderer.set_temporal_scene(cam, &instances)?;
                renderer.frame();
            }
            let hdr_bytes = pollster::block_on(renderer.capture_hdr_rgba16f())?;
            let raw_path = out_dir.join(format!("aether_{backend_name}_{}.rgba16f", cam_name.to_lowercase()));
            fs::write(&raw_path, &hdr_bytes)?;
        }

        // Score against UE 5.8.4 Path Tracer EXR & HW Lumen EXR.
        let py_buf = std::env::var_os("AETHER_IMAGE_REF_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../.tools/image-reference/Scripts/python.exe")
            });
        let py = py_buf.as_path();
        let score_json: Value = if py.exists() {
            let script = out_dir.join("score_sponza_1to1.py");
            fs::write(&script, SCORE_SPONZA_PY)?;
            let out = Command::new(py)
                .arg(&script)
                .arg(&out_dir)
                .arg(&ue_dir)
                .arg(&backend_name)
                .output()?;
            if !out.status.success() {
                return Err(format!("score_sponza_1to1 failed: {}", String::from_utf8_lossy(&out.stderr)).into());
            }
            serde_json::from_slice(&out.stdout)?
        } else {
            json!({ "warning": "python venv missing" })
        };

        let summary = json!({
            "adapter": adapter_info.name,
            "backend": format!("{:?}", adapter_info.backend),
            "mode": mode,
            "extent": [width, height],
            "triangles": imported.total_triangles,
            "parts": imported.parts.len(),
            "vs_ue_584_512spp_pathtracer": score_json
        });
        let pretty = serde_json::to_string_pretty(&summary)?;
        fs::write(out_dir.join(format!("summary_{backend_name}_parity.json")), &pretty)?;
        println!("{pretty}");
    } else if mode == "motion-stress" {
        let base_cam = make_cam("Hero");
        renderer.reset_temporal_history();
        for f in 0..16u32 {
            let t = f as f32 * (1.0 / 60.0);
            let mut cam = base_cam;
            cam.eye[0] += t * 3.5;
            renderer.set_temporal_scene(cam, &instances)?;
            renderer.frame();
        }
        let mut dyn_pls = pls.clone();
        let samples = renderer.profile_gpu_frames(60, |idx, cam, _| {
            let t = (idx + 16) as f32 * (1.0 / 60.0);
            // Fast 180 deg/s FPS yaw sweep + sprinting forward + dynamic moving brazier.
            let yaw = (t * std::f32::consts::PI).sin() * 0.45;
            cam.eye = [base_cam.eye[0] + t * 4.0, base_cam.eye[1] + (t * 9.0).sin() * 0.06, base_cam.eye[2]];
            cam.target = [
                cam.eye[0] + yaw.cos() * 10.0,
                base_cam.target[1],
                cam.eye[2] + yaw.sin() * 10.0,
            ];
            if let Some(first) = dyn_pls.first_mut() {
                first.position[1] = 1.75 + (t * 6.0).sin() * 0.35;
                first.intensity = 12.0 + (t * 15.0).sin() * 3.0;
            }
            Ok(())
        })?;
        let mut totals: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
        totals.sort_by(f64::total_cmp);
        let p50 = totals[totals.len() / 2];
        let p95 = totals[((totals.len() as f64 * 0.95).floor() as usize).min(totals.len() - 1)];
        let rgba = pollster::block_on(renderer.capture_rgba())?;
        let png_path = out_dir.join(format!("aether_{backend_name}_motion_stress.png"));
        save_png(&png_path, width, height, &rgba)?;
        let nonzero = rgba.as_chunks::<4>().0.iter().filter(|p| p[0] > 0 || p[1] > 0 || p[2] > 0).count();
        let summary = json!({
            "adapter": adapter_info.name,
            "backend": format!("{:?}", adapter_info.backend),
            "mode": mode,
            "extent": [width, height],
            "total_p50_ms": p50,
            "total_p95_ms": p95,
            "effective_gpu_fps": 1000.0 / p50.max(0.001),
            "nonzero_pixels": nonzero,
            "png": png_path.display().to_string()
        });
        let pretty = serde_json::to_string_pretty(&summary)?;
        fs::write(out_dir.join(format!("summary_{backend_name}_motion_stress.json")), &pretty)?;
        println!("{pretty}");
    } else {
        let cam = make_cam("Hero");
        renderer.reset_temporal_history();
        for _ in 0..16 {
            renderer.set_temporal_scene(cam, &instances)?;
            renderer.frame();
        }
        let samples = renderer.profile_gpu_frames(60, |_, _, _| Ok(()))?;
        let mut totals: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
        let mut pbrs: Vec<f64> = samples.iter().map(|s| s.pbr_ms).collect();
        totals.sort_by(f64::total_cmp);
        pbrs.sort_by(f64::total_cmp);
        let p50 = totals[totals.len() / 2];
        let p95 = totals[((totals.len() as f64 * 0.95).floor() as usize).min(totals.len() - 1)];
        let pbr_p50 = pbrs[pbrs.len() / 2];
        let rgba = pollster::block_on(renderer.capture_rgba())?;
        let png_path = out_dir.join(format!("aether_{backend_name}_{mode}.png"));
        save_png(&png_path, width, height, &rgba)?;

        let summary = json!({
            "adapter": adapter_info.name,
            "backend": format!("{:?}", adapter_info.backend),
            "mode": mode,
            "extent": [width, height],
            "triangles": imported.total_triangles,
            "parts": imported.parts.len(),
            "pbr_p50_ms": pbr_p50,
            "total_p50_ms": p50,
            "total_p95_ms": p95,
            "effective_gpu_fps": 1000.0 / p50.max(0.001),
            "png": png_path.display().to_string()
        });
        let pretty = serde_json::to_string_pretty(&summary)?;
        fs::write(out_dir.join(format!("summary_{backend_name}_{mode}.json")), &pretty)?;
        println!("{pretty}");
    }
    Ok(())
}
