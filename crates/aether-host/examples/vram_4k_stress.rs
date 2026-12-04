//! Isolated 4K (3840x2160) Super-Intense Ray Tracing & VRAM Stress Harness.
//!
//! Runs a single 4K scene per process so Windows per-process Dedicated GPU VRAM
//! (`\GPU Process Memory(pid_<PID>_*)\Dedicated Usage`) and `nvidia-smi` deltas
//! are 100% isolated with zero cross-scene memory carryover.
//!
//! Usage:
//!   vram_4k_stress --backend dx12|vulkan --scene studio4k|sponza4k|sponza4k_restir1024|megaworld4k --frames 90 --out-dir <DIR>

use aether_host::app::{AppConfig, NativeAgentSession};
use aether_host::asset_import::{import_asset, ChannelConvention, ImportOptions};
use aether_render::{
    build_meshlet_dag, generate_displaced_icosphere, preferred_instance_descriptor, Camera,
    CinematicPostConfig, ClearColor, DynamicLightGpu, FoliageField, GpuParticleConfig, Light,
    MeshInstance, MeshletGpuEngine, MeshletInstanceGpu, OitGlassDraw, OitVertex, Renderer,
    TerrainSystem, ToneMap, VolumetricCloudsConfig,
};
use glam::{Mat4, Vec3};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

const W: u32 = 3840;
const H: u32 = 2160;

fn save_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
    }
    let file = fs::File::create(path).map_err(|e| format!("create png: {e}"))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| format!("png header: {e}"))?;
    writer
        .write_image_data(rgba)
        .map_err(|e| format!("png write: {e}"))
}

fn percentile_stats(samples: &mut [f64]) -> (f64, f64) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    samples.sort_by(f64::total_cmp);
    let n = samples.len();
    let p50 = samples[n / 2];
    let p95 = samples[((n as f64 * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(n - 1)];
    (p50, p95)
}

fn profile_renderer(r: &mut Renderer, warmup: u32, frames: u32) -> Result<Value, String> {
    for _ in 0..warmup {
        r.frame();
    }
    let samples = r
        .profile_gpu_frames(frames, |_, _, _| Ok(()))
        .map_err(|e| format!("profile_gpu_frames: {e}"))?;
    let mut total: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
    let mut pbr: Vec<f64> = samples.iter().map(|s| s.pbr_ms).collect();
    let (total_p50, total_p95) = percentile_stats(&mut total);
    let (pbr_p50, _) = percentile_stats(&mut pbr);
    Ok(json!({
        "total_median_ms": total_p50,
        "total_p95_ms": total_p95,
        "pbr_median_ms": pbr_p50,
        "effective_gpu_fps": 1000.0 / total_p50.max(0.001),
        "measured_frames": samples.len()
    }))
}

fn select_adapter(backend: wgpu::Backends) -> Result<wgpu::Adapter, String> {
    let instance = wgpu::Instance::new(preferred_instance_descriptor(backend));
    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .map_err(|e| format!("request_adapter: {e}"))
}

fn make_curved_glass(
    center: [f32; 3],
    radius: f32,
    height: f32,
    color: [f32; 4],
    ior: f32,
    dispersion: f32,
) -> OitGlassDraw {
    let segs = 20u32;
    let rings = 8u32;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for r in 0..=rings {
        let v = r as f32 / rings as f32;
        let y = center[1] + (v - 0.5) * height;
        for s in 0..=segs {
            let u = s as f32 / segs as f32;
            let ang = (u - 0.5) * 1.15;
            let nx = ang.sin();
            let nz = ang.cos();
            let x = center[0] + nx * radius;
            let z = center[2] + (nz - 1.0) * radius;
            vertices.push(OitVertex {
                position: [x, y, z],
                normal: [nx, 0.0, nz],
            });
        }
    }
    let stride = segs + 1;
    for r in 0..rings {
        for s in 0..segs {
            let i0 = r * stride + s;
            let i1 = i0 + 1;
            let i2 = i0 + stride;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i1, i3, i0, i3, i2]);
        }
    }
    OitGlassDraw {
        vertices,
        indices,
        color,
        ior,
        roughness: 0.05,
        dispersion,
    }
}

fn run_studio_4k(
    backend: wgpu::Backends,
    backend_name: &str,
    frames: u32,
    out_dir: &Path,
) -> Result<Value, String> {
    let mut session = NativeAgentSession::open(AppConfig {
        width: W,
        height: H,
        backend,
        ray_traced_shadows: true,
        taa: true,
    })?;
    session.call(
        "native_render_config",
        json!({
            "studio_mode": true,
            "taa": true,
            "render_scale": 1.0,
            "skylight_samples": 12,
            "reflection_samples": 6,
            "rt_gi": true,
            "rt_denoise": 0.35,
            "tone_map": "aces",
            "exposure": 1.0,
            "reset_history": true
        }),
    )?;
    let prof = session.call(
        "native_profile_gpu",
        json!({ "warmup": 16, "frames": frames }),
    )?;
    let png_path = out_dir.join(format!("aether_{backend_name}_studio4k.png"));
    let _ = session.call(
        "native_capture_png",
        json!({ "frames": 4, "path": png_path.display().to_string() }),
    )?;
    Ok(json!({
        "scene": "studio4k",
        "backend": backend_name,
        "resolution": [W, H],
        "png": png_path.display().to_string(),
        "profile": prof
    }))
}

fn run_sponza_4k(
    backend: wgpu::Backends,
    backend_name: &str,
    frames: u32,
    out_dir: &Path,
) -> Result<Value, String> {
    let sponza_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../evidence/sponza-source/Sponza.gltf");
    if !sponza_path.exists() {
        return Err(format!("Sponza not found at {}", sponza_path.display()));
    }
    let mut session = NativeAgentSession::open(AppConfig {
        width: W,
        height: H,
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
    session.call(
        "native_render_config",
        json!({
            "taa": true,
            "render_scale": 1.0,
            "rcas_sharpness": 0.0,
            "skylight_samples": 2,
            "reflection_samples": 1,
            "rt_gi": true,
            "rt_denoise": 0.65,
            "tone_map": "aces",
            "exposure": 1.0,
            "reset_history": true
        }),
    )?;
    session.call(
        "native_set_atmosphere",
        json!({
            "fog_density": 0.0085,
            "fog_color": [0.95, 0.78, 0.56],
            "fog_height_falloff": 0.08,
            "bloom_intensity": 0.24,
            "bloom_threshold": 1.25,
            "godray_strength": 0.14
        }),
    )?;
    for origin in [
        [-4.954, 1.08, -1.765],
        [3.901, 1.08, -1.765],
        [-4.954, 1.08, 1.154],
        [3.901, 1.08, 1.154],
    ] {
        let _ = session.call(
            "native_spawn_particles",
            json!({ "origin": origin, "count": 64, "step_dt": 0.03 }),
        );
    }
    let prof = session.call(
        "native_profile_gpu",
        json!({ "warmup": 12, "frames": frames }),
    )?;
    let png_path = out_dir.join(format!("aether_{backend_name}_sponza4k.png"));
    let _ = session.call(
        "native_capture_png",
        json!({ "frames": 4, "path": png_path.display().to_string() }),
    )?;
    Ok(json!({
        "scene": "sponza4k",
        "backend": backend_name,
        "resolution": [W, H],
        "triangles": import_info["triangles"],
        "uploaded_maps": import_info["uploaded_maps"],
        "png": png_path.display().to_string(),
        "profile": prof
    }))
}

fn run_sponza_4k_restir_1024(
    backend: wgpu::Backends,
    backend_name: &str,
    frames: u32,
    out_dir: &Path,
) -> Result<Value, String> {
    let sponza_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../evidence/sponza-source/Sponza.gltf");
    if !sponza_path.exists() {
        return Err(format!("Sponza not found at {}", sponza_path.display()));
    }
    let adapter = select_adapter(backend)?;
    let info = adapter.get_info();
    let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
        W, H, &adapter, true,
    ))
    .map_err(|e| format!("open_offscreen_taa_on_adapter: {e}"))?;

    let scene = import_asset(
        &sponza_path,
        &ImportOptions {
            convention: ChannelConvention::Gltf,
            max_texture_dim: 2048,
            ..ImportOptions::default()
        },
    )?;
    let (meshes, materials, instances) = scene.gpu_materials();
    r.set_indexed_materials(&meshes, &materials)
        .map_err(|e| format!("set_indexed_materials: {e}"))?;
    let mesh_instances: Vec<MeshInstance> = instances.iter().map(|t| t.mesh).collect();
    r.set_instances(&mesh_instances);

    r.set_camera(Camera {
        eye: [-8.5, 2.0, -0.3],
        target: [3.5, 2.1, -0.3],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 52.0,
        znear: 0.1,
        zfar: 200.0,
    });
    r.set_clear(ClearColor {
        r: 0.14,
        g: 0.20,
        b: 0.28,
        a: 1.0,
    });
    r.set_light(Light {
        direction: [0.18, 0.94, 0.28],
        color: [1.0, 0.91, 0.76],
        intensity: 3.2,
    });
    r.set_tone_map(ToneMap::AcesFilmic);
    r.set_ray_traced_skylight_samples(2)
        .map_err(|e| format!("skylight: {e}"))?;
    r.set_ray_traced_reflections(1)
        .map_err(|e| format!("reflections: {e}"))?;
    r.set_ray_traced_gi(true)
        .map_err(|e| format!("rt_gi: {e}"))?;
    r.set_rt_denoise(0.55);

    // 1,024 dynamic colored lights across Sponza courtyard, colonnades, and upper galleries
    let mut lights = Vec::with_capacity(1024);
    for i in 0..1024u32 {
        let fi = i as f32;
        let x = -11.5 + (i % 32) as f32 * (23.0 / 31.0);
        let layer = (i / 32) % 4;
        let z = match layer {
            0 => -4.8 + ((i / 128) as f32) * 0.45,
            1 => -1.8 + ((i / 128) as f32) * 0.32,
            2 => 1.2 + ((i / 128) as f32) * 0.32,
            _ => 4.2 + ((i / 128) as f32) * 0.45,
        };
        let y = 1.2 + ((i / 128) % 3) as f32 * 2.4 + (fi * 0.37).sin().abs() * 0.6;
        let color = match i % 4 {
            0 => [1.0, 0.58, 0.22],
            1 => [0.25, 0.72, 1.0],
            2 => [1.0, 0.28, 0.55],
            _ => [0.35, 1.0, 0.52],
        };
        lights.push(DynamicLightGpu {
            position_radius: [x, y, z, 6.5],
            color_intensity: [color[0], color[1], color[2], 2.2],
            normal_area: [0.0, 0.0, 0.0, 0.0],
        });
    }
    r.set_dynamic_lights(&lights);
    r.set_restir_gi_enabled(true);
    r.set_restir_candidates(16);

    let prof = profile_renderer(&mut r, 12, frames)?;
    let png_path = out_dir.join(format!("aether_{backend_name}_sponza4k_restir1024.png"));
    let rgba = pollster::block_on(r.capture_rgba()).map_err(|e| format!("capture_rgba: {e}"))?;
    save_rgba_png(&png_path, W, H, &rgba)?;

    Ok(json!({
        "scene": "sponza4k_restir1024",
        "backend": backend_name,
        "adapter": info.name,
        "resolution": [W, H],
        "triangles": scene.total_triangles,
        "dynamic_lights": lights.len(),
        "albedo_mrt_enabled": true,
        "png": png_path.display().to_string(),
        "profile": prof
    }))
}

fn run_megaworld_4k(
    backend: wgpu::Backends,
    backend_name: &str,
    frames: u32,
    out_dir: &Path,
) -> Result<Value, String> {
    let adapter = select_adapter(backend)?;
    let info = adapter.get_info();
    let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
        W, H, &adapter, true,
    ))
    .map_err(|e| format!("open_offscreen_taa_on_adapter: {e}"))?;

    // 1. 10.48M virtualized MicroMesh triangles kept resident in VRAM
    let (sphere_verts, sphere_idx) = generate_displaced_icosphere(4, 3, 0.14, 1.0);
    let dag = build_meshlet_dag(&sphere_verts, &sphere_idx, 5);
    let mut mm_instances = Vec::with_capacity(640);
    for row in 0..32u32 {
        for col in 0..20u32 {
            let x = (col as f32 - 9.5) * 3.8;
            let z = -(row as f32) * 3.8 - 4.0;
            let y = ((row + col) as f32 * 0.4).sin() * 1.4;
            let model = Mat4::from_translation(Vec3::new(x, y, z));
            mm_instances.push(MeshletInstanceGpu {
                model: model.to_cols_array_2d(),
                albedo_metallic: [0.55, 0.65, 0.50, 0.0],
                roughness_scale: [0.65, 1.0, 0.0, 0.0],
            });
        }
    }
    let total_virtual_tris = dag.lod0_triangles as u64 * mm_instances.len() as u64;
    let mm_adapter = select_adapter(backend)?;
    let (mm_dev, mm_q) = pollster::block_on(mm_adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("aether-vram-megaworld-mm"),
        required_features: mm_adapter
            .features()
            .intersection(wgpu::Features::MULTI_DRAW_INDIRECT_COUNT),
        required_limits: mm_adapter.limits(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
    }))
    .map_err(|e| format!("mm device: {e}"))?;
    let mm_engine = MeshletGpuEngine::new(&mm_dev, &dag, &mm_instances, W, H)
        .map_err(|e| format!("MeshletGpuEngine::new: {e}"))?;

    // 2. Sculpted 128x128 Terrain + 65,536 Wind Foliage
    let mut terrain = TerrainSystem::generate_mountain_valley(128, 128, 42);
    terrain.sculpt_raise(0.0, -24.0, 26.0, 12.0);
    terrain.sculpt_smooth(0.0, -24.0, 20.0, 0.6);
    let foliage = FoliageField::scatter_on_terrain(&terrain, 65_536, 777);
    r.set_terrain(Some(&terrain));
    r.set_foliage(&foliage);

    // 3. 262,144 GPU Compute Particles
    let h0 = terrain.height_at(0.0, -8.0);
    r.configure_gpu_particles(Some(GpuParticleConfig {
        count: 262_144,
        emitter_origin: [0.0, h0 + 2.0, -8.0],
        gravity: -3.2,
        wind: [0.9, 0.1, -0.4],
        curl_strength: 2.2,
        floor_y: h0,
        color_start: [1.0, 0.72, 0.25, 0.85],
        color_end: [0.20, 0.82, 1.0, 0.0],
        size: 0.06,
    }));

    // 4. Hero PBR spheres + 3 Overlapping OIT Chromatic Glass Lenses
    r.set_instances(&[
        MeshInstance::dielectric([-3.2, h0 + 1.4, -10.0], 1.2, [0.92, 0.20, 0.18], 0.25),
        MeshInstance::metal_cube([0.0, h0 + 1.4, -10.5], 1.2, [0.95, 0.78, 0.30]),
        MeshInstance::dielectric([3.2, h0 + 1.4, -10.0], 1.2, [0.18, 0.45, 0.95], 0.20),
    ]);
    r.set_transparent_draws(vec![
        make_curved_glass([-1.8, h0 + 1.6, -6.2], 2.2, 3.0, [1.0, 0.72, 0.32, 0.38], 1.48, 0.05),
        make_curved_glass([0.0, h0 + 1.6, -5.8], 2.2, 3.0, [0.35, 0.85, 1.0, 0.36], 1.52, 0.065),
        make_curved_glass([1.8, h0 + 1.6, -5.4], 2.2, 3.0, [0.92, 0.40, 0.96, 0.38], 1.58, 0.08),
    ]);

    // 5. 1,024 Dynamic Lights + HW RT ReSTIR DI/GI + Volumetric Clouds + Bokeh DoF + Motion Blur
    let mut lights = Vec::with_capacity(1024);
    for i in 0..1024u32 {
        let ang = (i as f32) * 0.21;
        let rad = 3.0 + (i % 24) as f32 * 1.4;
        let lx = ang.cos() * rad;
        let lz = -10.0 + ang.sin() * rad;
        let ly = terrain.height_at(lx, lz) + 1.5 + (i % 5) as f32 * 0.6;
        let color = match i % 3 {
            0 => [1.0, 0.62, 0.25],
            1 => [0.25, 0.80, 1.0],
            _ => [1.0, 0.32, 0.68],
        };
        lights.push(DynamicLightGpu {
            position_radius: [lx, ly, lz, 8.0],
            color_intensity: [color[0], color[1], color[2], 2.5],
            normal_area: [0.0, 0.0, 0.0, 0.0],
        });
    }
    r.set_dynamic_lights(&lights);
    r.set_restir_gi_enabled(true);
    r.set_restir_candidates(16);

    r.set_camera(Camera {
        eye: [0.0, h0 + 4.5, 5.0],
        target: [0.0, h0 + 2.2, -12.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 50.0,
        znear: 0.1,
        zfar: 300.0,
    });
    r.set_light(Light {
        direction: [-0.45, 0.62, 0.64],
        color: [1.0, 0.84, 0.64],
        intensity: 4.5,
    });
    r.set_clear(ClearColor {
        r: 0.45,
        g: 0.60,
        b: 0.82,
        a: 1.0,
    });
    r.set_tone_map(ToneMap::AcesFilmic);
    r.set_ray_traced_skylight_samples(2)
        .map_err(|e| format!("skylight: {e}"))?;
    r.set_ray_traced_reflections(1)
        .map_err(|e| format!("refl: {e}"))?;
    r.set_ray_traced_gi(true)
        .map_err(|e| format!("rt_gi: {e}"))?;
    r.set_atmosphere(0.004, 0.06, [0.68, 0.78, 0.90], 0.20, 1.2);
    r.set_volumetric_clouds(VolumetricCloudsConfig {
        coverage: 0.52,
        density: 0.65,
        steps: 16,
        ..Default::default()
    });
    r.set_cinematic_post(CinematicPostConfig {
        dof_focus_distance: 15.0,
        dof_aperture: 0.12,
        motion_blur_strength: 0.45,
        ..Default::default()
    });
    r.set_weather_params(0.35, 0.25, 0.6, 1.0);

    // Execute MicroMesh 10.48M-tri GPU culling so its buffers & render targets are fully live in VRAM
    let mm_cam = Camera {
        eye: [0.0, 10.0, 12.0],
        target: [0.0, 0.0, -24.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 55.0,
        znear: 0.1,
        zfar: 300.0,
    };
    let mm_light = Light {
        direction: [-0.45, 0.62, 0.64],
        color: [1.0, 0.84, 0.64],
        intensity: 4.5,
    };
    mm_engine.cull_and_render_gpu_driven(
        &mm_dev,
        &mm_q,
        mm_cam,
        mm_light,
        1.5,
        [0.35, 0.25, 0.6, 1.0],
    );

    let prof = profile_renderer(&mut r, 12, frames)?;
    let png_path = out_dir.join(format!("aether_{backend_name}_megaworld4k.png"));
    let rgba = pollster::block_on(r.capture_rgba()).map_err(|e| format!("capture_rgba: {e}"))?;
    save_rgba_png(&png_path, W, H, &rgba)?;

    Ok(json!({
        "scene": "megaworld4k",
        "backend": backend_name,
        "adapter": info.name,
        "resolution": [W, H],
        "virtualized_micromesh_tris": total_virtual_tris,
        "foliage_instances": foliage.len(),
        "gpu_particles": 262_144,
        "dynamic_lights": lights.len(),
        "oit_glass_layers": 3,
        "png": png_path.display().to_string(),
        "profile": prof
    }))
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let mut backend_str = "dx12".to_string();
    let mut scene = "sponza4k".to_string();
    let mut frames = 90u32;
    let mut out_dir = std::env::var_os("AETHER_EVIDENCE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/evidence"))
        .join("vram-4k-rt-stress");

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--backend" if i + 1 < args.len() => {
                backend_str = args[i + 1].to_lowercase();
                i += 2;
            }
            "--scene" if i + 1 < args.len() => {
                scene = args[i + 1].to_lowercase();
                i += 2;
            }
            "--frames" if i + 1 < args.len() => {
                frames = args[i + 1].parse().unwrap_or(90);
                i += 2;
            }
            "--out-dir" if i + 1 < args.len() => {
                out_dir = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            _ => i += 1,
        }
    }
    fs::create_dir_all(&out_dir).map_err(|e| format!("create out_dir: {e}"))?;

    let backend = match backend_str.as_str() {
        "dx12" => wgpu::Backends::DX12,
        "vulkan" => wgpu::Backends::VULKAN,
        other => return Err(format!("unsupported backend: {other}")),
    };

    let t0 = Instant::now();
    let mut report = match scene.as_str() {
        "studio4k" => run_studio_4k(backend, &backend_str, frames, &out_dir)?,
        "sponza4k" => run_sponza_4k(backend, &backend_str, frames, &out_dir)?,
        "sponza4k_restir1024" => run_sponza_4k_restir_1024(backend, &backend_str, frames, &out_dir)?,
        "megaworld4k" => run_megaworld_4k(backend, &backend_str, frames, &out_dir)?,
        other => return Err(format!("unknown scene: {other}")),
    };
    report["wall_seconds"] = json!(t0.elapsed().as_secs_f64());

    let json_path = out_dir.join(format!("aether_{backend_str}_{scene}.json"));
    fs::write(
        &json_path,
        serde_json::to_string_pretty(&report).unwrap_or_default(),
    )
    .map_err(|e| format!("write json: {e}"))?;
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
    Ok(())
}
