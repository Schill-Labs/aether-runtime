//! Aether Engine Full-Engine GPU & CPU Benchmark Suite and 1080p Visual Showcase.
//!
//! Benchmarks all full-engine GPU & CPU systems on DX12 and Vulkan and exports
//! 5 1920x1080 showcase PNGs to `--out-dir` (default:
//! `target/evidence/full-engine-showcase/` or `$AETHER_EVIDENCE_DIR/full-engine-showcase/`):
//!
//!   1. Terrain Clipmap + 65,536 GPU-Instanced Wind Foliage (`1080p` & `4K` median/p95 GPU ms)
//!      -> `01_terrain_foliage_world.png`
//!   2. 262,144 GPU-Simulated Niagara-Class Compute Particles + Water Wakes (`1080p` & `4K`)
//!      -> `02_gpu_particles_262k.png`
//!   3. Order-Independent Transparency & RT Glass Refraction (`1080p`)
//!      -> `03_oit_glass_refraction.png`
//!   4. Albedo-Modulated 1,024-Light HW RT ReSTIR DI/GI (`1080p`)
//!      -> `04_restir_albedo_1024_lights.png`
//!   5. AI-Built Playable Game Showcase (`1080p`)
//!      -> `05_ai_built_playable_game.png`
//!   6. BC7 GPU Block Texture Compression + `.apak` Bundle Cook Benchmark
//!   7. Full AAA CPU Gameplay Tick Benchmark (100 iterations median/p95 ms & Hz)
//!
//! CLI flags:
//!   `--backend dx12|vulkan|both` (default: `both`)
//!   `--out-dir <path>` (default: `target/evidence/full-engine-showcase`)

use aether_core::net_replication::{
    meters_to_mm, step_player_kinematics, ActorDelta, LagCompHistory, PlayerInputCmd,
    ReplicatedActor, ReplicatedWorldState,
};
use aether_core::{
    ccd_sweep_sphere, encode_ima_adpcm, AcousticWorld, AiPerception, Anchor, AudioCue, AudioMixer,
    BehaviorTree, Blackboard, BtNode, CameraKeyframe, CharacterController, CompareOp, EventCue,
    HrtfSpatializer, JointConstraint, JointKind, JointSolver, LogicContext, LogicGraph,
    LogicNodeKind, LogicTrigger, MathOpKind, MixerBus, MorphTarget, MorphTargetRig, ObstacleAabb,
    ReverbZone, SceneGraph, SensorConfig, Sequencer, TransformKeyframe, TransformTrack,
    UiLayoutEngine, UiNode, UiNodeKind, VehicleRig, WeatherCue, WeatherPreset, WeatherSystem,
};
use aether_render::{
    compress_rgba_to_bc7_mode6, generate_displaced_icosphere, upload_bc7_texture_or_fallback,
    ApakReader, ApakWriter, Camera, CinematicPostConfig, DynamicLightGpu, FoliageField,
    GpuParticleConfig, IndexedMesh, Light, LocalFogVolume, MeshInstance, OitGlassDraw, OitVertex,
    Renderer, TemporalInstance, TerrainSystem, ToneMap, Vertex, VolumetricCloudsConfig,
    WaterWakeSim,
};
use glam::{Quat, Vec3};
use serde_json::json;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::Instant;

// ============================================================================
// Helpers: PNG Export, Statistics, Procedural Meshes
// ============================================================================

fn save_rgba_png(
    path: &Path,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = fs::File::create(path)?;
    let w = BufWriter::new(file);
    let mut enc = png::Encoder::new(w, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(rgba)?;
    Ok(())
}

fn percentile_stats(samples: &mut [f64]) -> (f64, f64) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    samples.sort_by(f64::total_cmp);
    let n = samples.len();
    let p50 = samples[n / 2];
    let p95_idx = ((n as f64 * 0.95).ceil() as usize).saturating_sub(1).min(n - 1);
    let p95 = samples[p95_idx];
    (p50, p95)
}

fn measure_renderer_gpu_ms(
    renderer: &mut Renderer,
    frames: u32,
) -> Result<(f64, f64), Box<dyn std::error::Error>> {
    let samples = renderer.profile_gpu_frames(frames, |_, _, _| Ok(()))?;
    let mut ms: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
    Ok(percentile_stats(&mut ms))
}

fn make_floor_mesh(half_size: f32, y: f32) -> IndexedMesh {
    let verts = vec![
        Vertex { position: [-half_size, y, -half_size], normal: [0.0, 1.0, 0.0] },
        Vertex { position: [-half_size, y,  half_size], normal: [0.0, 1.0, 0.0] },
        Vertex { position: [ half_size, y,  half_size], normal: [0.0, 1.0, 0.0] },
        Vertex { position: [ half_size, y, -half_size], normal: [0.0, 1.0, 0.0] },
    ];
    IndexedMesh {
        vertices: verts,
        indices: vec![0, 1, 2, 0, 2, 3],
        emission: [0.0; 3],
    }
}

fn make_box_mesh(hx: f32, hy: f32, hz: f32) -> IndexedMesh {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([ 0.0,  0.0,  1.0], [[-hx, -hy,  hz], [ hx, -hy,  hz], [ hx,  hy,  hz], [-hx,  hy,  hz]]),
        ([ 0.0,  0.0, -1.0], [[ hx, -hy, -hz], [-hx, -hy, -hz], [-hx,  hy, -hz], [ hx,  hy, -hz]]),
        ([ 1.0,  0.0,  0.0], [[ hx, -hy,  hz], [ hx, -hy, -hz], [ hx,  hy, -hz], [ hx,  hy,  hz]]),
        ([-1.0,  0.0,  0.0], [[-hx, -hy, -hz], [-hx, -hy,  hz], [-hx,  hy,  hz], [-hx,  hy, -hz]]),
        ([ 0.0,  1.0,  0.0], [[-hx,  hy,  hz], [ hx,  hy,  hz], [ hx,  hy, -hz], [-hx,  hy, -hz]]),
        ([ 0.0, -1.0,  0.0], [[-hx, -hy, -hz], [ hx, -hy, -hz], [ hx, -hy,  hz], [-hx, -hy,  hz]]),
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (n, quad) in faces {
        let base = vertices.len() as u32;
        for p in quad {
            vertices.push(Vertex { position: p, normal: n });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    IndexedMesh {
        vertices,
        indices,
        emission: [0.0; 3],
    }
}

fn make_capsule_mesh(radius: f32, half_cylinder: f32, segs: u32, hemi_rings: u32) -> IndexedMesh {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let total_rings = hemi_rings * 2 + 1;
    for r in 0..=total_rings {
        let (y, ring_r, ny) = if r <= hemi_rings {
            let t = r as f32 / hemi_rings as f32;
            let phi = std::f32::consts::FRAC_PI_2 * (1.0 - t);
            (half_cylinder + radius * phi.sin(), radius * phi.cos(), phi.sin())
        } else {
            let t = (r - hemi_rings - 1) as f32 / hemi_rings as f32;
            let phi = std::f32::consts::FRAC_PI_2 * t;
            (-half_cylinder - radius * phi.sin(), radius * phi.cos(), -phi.sin())
        };
        let n_xz = (1.0 - ny * ny).max(0.0).sqrt();
        for s in 0..=segs {
            let theta = (s as f32 / segs as f32) * std::f32::consts::TAU;
            let (ct, st) = (theta.cos(), theta.sin());
            vertices.push(Vertex {
                position: [ring_r * ct, y, ring_r * st],
                normal: [n_xz * ct, ny, n_xz * st],
            });
        }
    }
    let stride = segs + 1;
    for r in 0..total_rings {
        for s in 0..segs {
            let i0 = r * stride + s;
            let i1 = i0 + 1;
            let i2 = i0 + stride;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }
    IndexedMesh {
        vertices,
        indices,
        emission: [0.0; 3],
    }
}

/// Build a curved refractive glass lens/pane for `OitGlassDraw`.
fn make_curved_lens_oit(
    center: [f32; 3],
    width: f32,
    height: f32,
    curve_depth: f32,
    yaw_rad: f32,
    segs_x: u32,
    segs_y: u32,
) -> (Vec<OitVertex>, Vec<u32>) {
    let mut vertices = Vec::with_capacity(((segs_x + 1) * (segs_y + 1)) as usize);
    let mut indices = Vec::with_capacity((segs_x * segs_y * 6) as usize);
    let (cy, sy) = (yaw_rad.cos(), yaw_rad.sin());

    for iy in 0..=segs_y {
        let v = iy as f32 / segs_y as f32;
        let ly = (v - 0.5) * height;
        let ny_curve = (v - 0.5) * 2.0;
        for ix in 0..=segs_x {
            let u = ix as f32 / segs_x as f32;
            let lx = (u - 0.5) * width;
            let nx_curve = (u - 0.5) * 2.0;
            let r2 = (nx_curve * nx_curve + ny_curve * ny_curve * 0.65).min(1.5);
            let lz = curve_depth * (1.0 - r2 * 0.55);

            // Analytic gradient for smooth lens refraction normals
            let dz_dx = -curve_depth * 0.55 * (4.0 * (u - 0.5) / width);
            let dz_dy = -curve_depth * 0.55 * 0.65 * (4.0 * (v - 0.5) / height);
            let n_local = Vec3::new(-dz_dx, -dz_dy, 1.0).normalize();

            let rx = lx * cy + lz * sy;
            let rz = -lx * sy + lz * cy;
            let rnx = n_local.x * cy + n_local.z * sy;
            let rnz = -n_local.x * sy + n_local.z * cy;

            vertices.push(OitVertex {
                position: [center[0] + rx, center[1] + ly, center[2] + rz],
                normal: [rnx, n_local.y, rnz],
            });
        }
    }
    let stride = segs_x + 1;
    for iy in 0..segs_y {
        for ix in 0..segs_x {
            let i0 = iy * stride + ix;
            let i1 = i0 + 1;
            let i2 = i0 + stride;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i1, i2, i1, i3, i2]);
        }
    }
    (vertices, indices)
}

/// Build a shimmering curved elliptical glass portal for Showcase 05.
fn make_portal_lens_oit(
    center: [f32; 3],
    radius_x: f32,
    radius_y: f32,
    bulge: f32,
    segs: u32,
    rings: u32,
) -> (Vec<OitVertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    vertices.push(OitVertex {
        position: [center[0], center[1], center[2] + bulge],
        normal: [0.0, 0.0, 1.0],
    });
    for r in 1..=rings {
        let frac = r as f32 / rings as f32;
        let z_off = bulge * (1.0 - frac * frac);
        for s in 0..segs {
            let a = (s as f32 / segs as f32) * std::f32::consts::TAU;
            let x = a.cos() * radius_x * frac;
            let y = a.sin() * radius_y * frac;
            let n = Vec3::new(
                a.cos() * frac * 0.45,
                a.sin() * frac * 0.45,
                1.0,
            )
            .normalize();
            vertices.push(OitVertex {
                position: [center[0] + x, center[1] + y, center[2] + z_off],
                normal: [n.x, n.y, n.z],
            });
        }
    }
    for s in 0..segs {
        let next = (s + 1) % segs;
        indices.extend_from_slice(&[0, 1 + s, 1 + next]);
    }
    for r in 1..rings {
        let base0 = 1 + (r - 1) * segs;
        let base1 = 1 + r * segs;
        for s in 0..segs {
            let next = (s + 1) % segs;
            indices.extend_from_slice(&[
                base0 + s,
                base1 + s,
                base0 + next,
                base0 + next,
                base1 + s,
                base1 + next,
            ]);
        }
    }
    (vertices, indices)
}

// ============================================================================
// GPU Benchmarks & 5x 1920x1080 Showcase PNG Exports
// ============================================================================

fn bench_gpu_backend(
    backend: wgpu::Backends,
    label: &str,
    export_dir: Option<&Path>,
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(aether_render::preferred_instance_descriptor(backend));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))?;
    let info = adapter.get_info();
    let mut exported_pngs: Vec<String> = Vec::new();

    // =========================================================================
    // 1. Terrain Clipmap + 65,536 GPU-Instanced Wind Foliage (1080p & 4K)
    // =========================================================================
    let mut terrain = TerrainSystem::generate_mountain_valley(128, 128, 42);
    // Sculpt a dramatic central alpine peak, flanking ridges, and a smooth sunlit valley floor
    terrain.sculpt_raise(0.0, -24.0, 30.0, 14.5);
    terrain.sculpt_raise(-28.0, -10.0, 24.0, 8.5);
    terrain.sculpt_raise(28.0, -8.0, 24.0, 7.5);
    terrain.sculpt_raise(0.0, 10.0, 20.0, -3.5);
    terrain.sculpt_smooth(0.0, 2.0, 22.0, 0.45);
    let foliage = FoliageField::scatter_on_terrain(&terrain, 65_536, 1337);

    let cam_terrain = Camera {
        eye: [0.0, terrain.height_at(0.0, 36.0) + 12.5, 36.0],
        target: [0.0, terrain.height_at(0.0, -18.0) * 0.55 + 4.0, -18.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 52.0,
        znear: 0.2,
        zfar: 320.0,
    };
    let sunset_sun = Light {
        direction: [0.74, 0.28, -0.60],
        color: [1.0, 0.78, 0.52],
        intensity: 3.1,
    };
    let hidden_anchor_mesh = vec![make_box_mesh(0.05, 0.05, 0.05)];
    let hidden_anchor_inst = [TemporalInstance {
        id: 9001,
        mesh: MeshInstance::dielectric([0.0, -120.0, 0.0], 0.1, [0.2; 3], 0.8),
    }];

    let mut terrain_res = serde_json::Map::new();
    for (res_name, w, h) in [("1080p", 1920u32, 1080u32), ("4k", 3840u32, 2160u32)] {
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(w, h, &adapter, true))?;
        r.set_indexed_materials(&hidden_anchor_mesh, &[None])?;
        r.set_terrain(Some(&terrain));
        r.set_foliage(&foliage);
        r.set_tone_map(ToneMap::AcesFilmic);
        let _ = r.set_exposure(0.92);
        r.set_light(sunset_sun);
        r.set_ibl_intensity(0.62);
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_atmosphere(0.007, 0.10, [0.92, 0.62, 0.42], 0.22, 0.68);
        r.set_volumetric_clouds(VolumetricCloudsConfig {
            coverage: 0.56,
            density: 1.05,
            altitude_m: 1300.0,
            time_s: 18.0,
            wind_xz: [12.0, 5.0],
            silver_lining: 1.45,
            steps: 22,
        });
        r.set_weather_params(3.0, 0.0, 0.0, 0.65);
        r.set_temporal_scene(cam_terrain, &hidden_anchor_inst)?;
        for _ in 0..16 {
            r.frame();
        }
        if res_name == "1080p" {
            if let Some(dir) = export_dir {
                let rgba = pollster::block_on(r.capture_rgba())?;
                let p = dir.join("01_terrain_foliage_world.png");
                save_rgba_png(&p, w, h, &rgba)?;
                exported_pngs.push(p.display().to_string());
            }
        }
        let (p50, p95) = measure_renderer_gpu_ms(&mut r, 24)?;
        terrain_res.insert(
            res_name.to_string(),
            json!({
                "resolution": format!("{w}x{h}"),
                "terrain_grid": [terrain.width, terrain.depth],
                "foliage_instances": foliage.len(),
                "median_gpu_ms": p50,
                "p95_gpu_ms": p95,
                "fps_p50": 1000.0 / p50.max(1e-4)
            }),
        );
    }

    // =========================================================================
    // 2. 262,144 GPU-Simulated Niagara-Class Compute Particles + Water Wakes (1080p & 4K)
    // =========================================================================
    let mut wake_sim = WaterWakeSim::new(64, 64, 16.0);
    wake_sim.add_splash(0.0, 0.0, 1.8, 0.55);
    wake_sim.add_splash(-2.6, 1.4, 1.1, 0.35);
    wake_sim.add_splash(2.6, -1.2, 1.1, 0.35);
    let t_wake = Instant::now();
    for step in 0..24 {
        if step % 8 == 0 {
            let a = step as f32 * 0.4;
            wake_sim.add_splash(a.cos() * 2.2, a.sin() * 2.2, 0.9, 0.25);
        }
        wake_sim.step(1.0 / 60.0);
    }
    let wake_24_steps_ms = t_wake.elapsed().as_secs_f64() * 1000.0;
    let wake_center_h = wake_sim.height_at(0.0, 0.0);
    let wake_buoyancy = wake_sim.buoyancy_force([0.0, -0.2, 0.0], 0.5, 1000.0);

    let particle_cfg = GpuParticleConfig {
        count: 262_144,
        emitter_origin: [0.0, 1.1, 0.0],
        gravity: -3.5,
        wind: [0.35, 0.22, -0.18],
        curl_strength: 2.4,
        floor_y: 0.0,
        color_start: [4.6, 2.1, 0.42, 0.92],
        color_end: [0.18, 1.95, 3.8, 0.0],
        size: 0.045,
    };
    let dark_floor = vec![make_floor_mesh(28.0, 0.0)];
    let dark_floor_inst = [TemporalInstance {
        id: 2001,
        mesh: MeshInstance::metal_cube([0.0, 0.0, 0.0], 1.0, [0.06, 0.07, 0.09]),
    }];
    let cam_particles = Camera {
        eye: [0.0, 3.6, 9.2],
        target: [0.0, 1.8, 0.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 50.0,
        znear: 0.1,
        zfar: 180.0,
    };

    let mut particles_res = serde_json::Map::new();
    for (res_name, w, h) in [("1080p", 1920u32, 1080u32), ("4k", 3840u32, 2160u32)] {
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(w, h, &adapter, true))?;
        r.set_indexed_materials(&dark_floor, &[None])?;
        r.set_tone_map(ToneMap::AcesFilmic);
        let _ = r.set_exposure(0.95);
        r.set_light(Light {
            direction: [0.35, 0.72, 0.60],
            color: [0.55, 0.72, 1.0],
            intensity: 0.55,
        });
        r.set_ibl_intensity(0.18);
        r.set_ssr(true);
        r.set_bounce_field(false);
        r.set_atmosphere(0.012, 0.15, [0.04, 0.06, 0.12], 0.12, 0.0);
        r.configure_gpu_particles(Some(particle_cfg));
        r.set_temporal_scene(cam_particles, &dark_floor_inst)?;
        // Simulate 24 frames so swirling vortex trails & floor bounce arcs develop fully
        for _ in 0..24 {
            r.frame();
        }
        if res_name == "1080p" {
            if let Some(dir) = export_dir {
                let rgba = pollster::block_on(r.capture_rgba())?;
                let p = dir.join("02_gpu_particles_262k.png");
                save_rgba_png(&p, w, h, &rgba)?;
                exported_pngs.push(p.display().to_string());
            }
        }
        let (p50, p95) = measure_renderer_gpu_ms(&mut r, 24)?;
        particles_res.insert(
            res_name.to_string(),
            json!({
                "resolution": format!("{w}x{h}"),
                "particle_count": particle_cfg.count,
                "median_gpu_ms": p50,
                "p95_gpu_ms": p95,
                "fps_p50": 1000.0 / p50.max(1e-4)
            }),
        );
    }

    // =========================================================================
    // 3. Order-Independent Transparency & RT Glass Refraction (1080p)
    // =========================================================================
    let (sv, si) = generate_displaced_icosphere(32, 64, 0.78, 0.0);
    let smooth_sphere = IndexedMesh {
        vertices: sv,
        indices: si,
        emission: [0.0; 3],
    };
    let pillar_mesh = make_box_mesh(0.45, 1.9, 0.45);
    let oit_bg_meshes = vec![
        make_floor_mesh(24.0, 0.0),
        pillar_mesh.clone(),
        pillar_mesh.clone(),
        pillar_mesh.clone(),
        pillar_mesh.clone(),
        smooth_sphere.clone(),
        smooth_sphere.clone(),
        smooth_sphere.clone(),
    ];
    let oit_bg_insts = [
        TemporalInstance { id: 300, mesh: MeshInstance::dielectric([ 0.0, 0.0,  0.0], 1.0, [0.22, 0.23, 0.26], 0.30) },
        TemporalInstance { id: 301, mesh: MeshInstance::dielectric([-3.6, 1.9, -2.6], 1.0, [0.92, 0.14, 0.14], 0.28) },
        TemporalInstance { id: 302, mesh: MeshInstance::dielectric([-1.2, 1.9, -3.2], 1.0, [0.10, 0.80, 0.30], 0.28) },
        TemporalInstance { id: 303, mesh: MeshInstance::dielectric([ 1.2, 1.9, -3.2], 1.0, [0.12, 0.36, 0.94], 0.28) },
        TemporalInstance { id: 304, mesh: MeshInstance::metal_cube([ 3.6, 1.9, -2.6], 1.0, [0.96, 0.74, 0.16]) },
        TemporalInstance { id: 305, mesh: MeshInstance::dielectric([-2.2, 0.80, -1.2], 1.0, [0.95, 0.42, 0.08], 0.22) },
        TemporalInstance { id: 306, mesh: MeshInstance::metal_cube([ 0.0, 0.80, -1.5], 1.0, [0.92, 0.92, 0.96]) },
        TemporalInstance { id: 307, mesh: MeshInstance::dielectric([ 2.2, 0.80, -1.2], 1.0, [0.72, 0.16, 0.92], 0.22) },
    ];

    let (lens1_v, lens1_i) = make_curved_lens_oit([-1.35, 1.55, 1.25], 2.5, 2.3, 0.42, 0.18, 24, 24);
    let (lens2_v, lens2_i) = make_curved_lens_oit([ 0.05, 1.65, 2.05], 2.5, 2.3, 0.48, -0.06, 24, 24);
    let (lens3_v, lens3_i) = make_curved_lens_oit([ 1.35, 1.55, 2.75], 2.5, 2.3, 0.44, -0.20, 24, 24);
    let oit_draws = vec![
        OitGlassDraw {
            vertices: lens1_v,
            indices: lens1_i,
            color: [1.0, 0.64, 0.16, 0.42], // Amber glass
            ior: 1.48,
            roughness: 0.05,
            dispersion: 0.045,
        },
        OitGlassDraw {
            vertices: lens2_v,
            indices: lens2_i,
            color: [0.14, 0.88, 1.0, 0.38], // Cyan crystal
            ior: 1.52,
            roughness: 0.04,
            dispersion: 0.062,
        },
        OitGlassDraw {
            vertices: lens3_v,
            indices: lens3_i,
            color: [0.96, 0.22, 0.78, 0.50], // Magenta prism
            ior: 1.58,
            roughness: 0.06,
            dispersion: 0.08,
        },
    ];
    let cam_oit = Camera {
        eye: [0.0, 2.15, 7.2],
        target: [0.0, 1.45, -1.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 48.0,
        znear: 0.1,
        zfar: 150.0,
    };

    let (oit_p50, oit_p95) = {
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            1920,
            1080,
            &adapter,
            true,
        ))?;
        r.set_indexed_materials(&oit_bg_meshes, &vec![None; oit_bg_meshes.len()])?;
        r.set_transparent_draws(oit_draws);
        r.set_tone_map(ToneMap::AcesFilmic);
        let _ = r.set_exposure(0.92);
        r.set_light(Light {
            direction: [0.62, 0.64, 0.45],
            color: [1.0, 0.95, 0.88],
            intensity: 2.8,
        });
        r.set_ibl_intensity(0.75);
        r.set_ray_traced_skylight_samples(2)?;
        r.set_ray_traced_reflections(1)?;
        r.set_atmosphere(0.005, 0.10, [0.56, 0.70, 0.88], 0.15, 0.30);
        r.set_temporal_scene(cam_oit, &oit_bg_insts)?;
        for _ in 0..16 {
            r.frame();
        }
        if let Some(dir) = export_dir {
            let rgba = pollster::block_on(r.capture_rgba())?;
            let p = dir.join("03_oit_glass_refraction.png");
            save_rgba_png(&p, 1920, 1080, &rgba)?;
            exported_pngs.push(p.display().to_string());
        }
        measure_renderer_gpu_ms(&mut r, 24)?
    };

    // =========================================================================
    // 4. Albedo-Modulated 1,024-Light HW RT ReSTIR DI/GI (1080p)
    // =========================================================================
    let restir_meshes = vec![
        make_floor_mesh(20.0, 0.0),
        pillar_mesh.clone(),
        pillar_mesh.clone(),
        pillar_mesh.clone(),
        pillar_mesh.clone(),
        smooth_sphere.clone(),
        smooth_sphere.clone(),
        smooth_sphere.clone(),
        smooth_sphere.clone(),
    ];
    let restir_insts = [
        TemporalInstance { id: 400, mesh: MeshInstance::dielectric([ 0.0, 0.0,  0.0], 1.0, [0.58, 0.56, 0.54], 0.42) },
        // Strongly colored gallery pillars (crimson, cobalt, emerald, gold)
        TemporalInstance { id: 401, mesh: MeshInstance::dielectric([-3.6, 1.9, -2.2], 1.0, [0.88, 0.08, 0.08], 0.36) },
        TemporalInstance { id: 402, mesh: MeshInstance::dielectric([ 3.6, 1.9, -2.2], 1.0, [0.08, 0.28, 0.92], 0.36) },
        TemporalInstance { id: 403, mesh: MeshInstance::dielectric([-3.6, 1.9,  2.0], 1.0, [0.08, 0.78, 0.24], 0.36) },
        TemporalInstance { id: 404, mesh: MeshInstance::dielectric([ 3.6, 1.9,  2.0], 1.0, [0.95, 0.74, 0.14], 0.28) },
        // Strongly colored hero spheres
        TemporalInstance { id: 405, mesh: MeshInstance::dielectric([-2.2, 0.80, 0.2], 1.0, [0.90, 0.07, 0.10], 0.26) },
        TemporalInstance { id: 406, mesh: MeshInstance::dielectric([-0.75, 0.80, -0.4], 1.0, [0.07, 0.30, 0.94], 0.26) },
        TemporalInstance { id: 407, mesh: MeshInstance::dielectric([ 0.75, 0.80, -0.4], 1.0, [0.08, 0.82, 0.26], 0.26) },
        TemporalInstance { id: 408, mesh: MeshInstance::metal_cube([ 2.2, 0.80, 0.2], 1.0, [0.96, 0.76, 0.16]) },
    ];
    let mut restir_lights = Vec::with_capacity(1024);
    for i in 0..1024u32 {
        let gx = (i % 32) as f32 / 31.0 - 0.5;
        let gz = (i / 32) as f32 / 31.0 - 0.5;
        let wx = gx * 14.0;
        let wz = gz * 14.0;
        let (cr, cg, cb) = if (i % 4) == 0 {
            (1.0, 0.92, 0.80) // crisp warm gallery spotlights
        } else if wx < -1.8 {
            (1.0, 0.58, 0.24)
        } else if wx > 1.8 {
            (0.28, 0.78, 1.0)
        } else {
            (0.88, 0.94, 1.0)
        };
        restir_lights.push(DynamicLightGpu {
            position_radius: [wx, 1.85 + (i % 4) as f32 * 0.42, wz, 5.2],
            color_intensity: [cr, cg, cb, 0.18],
            normal_area: [0.0; 4],
        });
    }
    let cam_restir = Camera {
        eye: [0.0, 4.2, 8.8],
        target: [0.0, 1.0, -0.4],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 50.0,
        znear: 0.1,
        zfar: 150.0,
    };

    let (restir_p50, restir_p95) = {
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            1920,
            1080,
            &adapter,
            true,
        ))?;
        r.set_indexed_materials(&restir_meshes, &vec![None; restir_meshes.len()])?;
        r.set_tone_map(ToneMap::AcesFilmic);
        let _ = r.set_exposure(1.0);
        r.set_light(Light {
            direction: [0.0, 1.0, 0.0],
            color: [0.16, 0.20, 0.30],
            intensity: 0.08,
        });
        r.set_ibl_intensity(0.06);
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_rt_denoise(0.60);
        r.set_atmosphere(0.0, 0.1, [0.05, 0.06, 0.09], 0.35, 0.0);
        r.set_dynamic_lights(&restir_lights);
        r.set_restir_gi_enabled(true);
        r.set_restir_candidates(24);
        r.set_temporal_scene(cam_restir, &restir_insts)?;
        for _ in 0..24 {
            r.frame();
        }
        if let Some(dir) = export_dir {
            let rgba = pollster::block_on(r.capture_rgba())?;
            let p = dir.join("04_restir_albedo_1024_lights.png");
            save_rgba_png(&p, 1920, 1080, &rgba)?;
            exported_pngs.push(p.display().to_string());
        }
        measure_renderer_gpu_ms(&mut r, 24)?
    };

    // =========================================================================
    // 5. AI-Built Playable Game Showcase (1080p)
    //    Terrain + 16,384 foliage + Golden-Hour Weather + Clouds + 64 Torch Lights
    //    + 32,768 Embers + Hero/Guard Capsules + Glass Portal + Sequencer Camera Rail
    // =========================================================================
    let mut game_terrain = TerrainSystem::generate_mountain_valley(128, 128, 77);
    game_terrain.sculpt_raise(0.0, -26.0, 28.0, 13.0);
    game_terrain.sculpt_raise(-24.0, -12.0, 20.0, 7.0);
    game_terrain.sculpt_raise(24.0, -12.0, 20.0, 7.0);
    game_terrain.sculpt_flatten(0.0, 0.0, 10.5, 4.0, 0.85);
    game_terrain.sculpt_smooth(0.0, 0.0, 14.0, 0.5);
    let game_foliage = FoliageField::scatter_on_terrain(&game_terrain, 16_384, 2026);

    let mut game_weather = WeatherSystem::from_preset(WeatherPreset::PartlyCloudy);
    for _ in 0..10 {
        game_weather.step(0.1, Vec3::ZERO);
    }

    // Sequencer camera rail drives the hero showcase shot
    let mut game_seq = Sequencer::new();
    let courtyard_y = game_terrain.height_at(0.0, 0.0);
    game_seq.camera_keys = vec![
        CameraKeyframe {
            time: 0.0,
            pos: Vec3::new(-9.0, courtyard_y + 5.2, 16.0),
            target: Vec3::new(0.0, courtyard_y + 2.2, -4.0),
            fov_deg: 52.0,
            aperture: 2.8,
        },
        CameraKeyframe {
            time: 2.5,
            pos: Vec3::new(-3.2, courtyard_y + 3.8, 12.8),
            target: Vec3::new(0.0, courtyard_y + 2.0, -3.5),
            fov_deg: 50.0,
            aperture: 2.4,
        },
        CameraKeyframe {
            time: 5.0,
            pos: Vec3::new(6.5, courtyard_y + 4.8, 14.5),
            target: Vec3::new(0.0, courtyard_y + 2.0, -4.0),
            fov_deg: 50.0,
            aperture: 2.8,
        },
    ];
    let seq_frame = game_seq.evaluate(2.5);
    let cam_game = Camera {
        eye: seq_frame.camera_pos.to_array(),
        target: seq_frame.camera_target.to_array(),
        up: [0.0, 1.0, 0.0],
        fovy_deg: seq_frame.fov_deg,
        znear: 0.15,
        zfar: 320.0,
    };

    let capsule = make_capsule_mesh(0.42, 0.62, 20, 8);
    let portal_pillar = make_box_mesh(0.38, 2.4, 0.38);
    let game_meshes = vec![
        capsule.clone(),       // Hero
        capsule.clone(),       // Guard 1
        capsule.clone(),       // Guard 2
        portal_pillar.clone(), // Portal left arch pillar
        portal_pillar.clone(), // Portal right arch pillar
        make_box_mesh(2.6, 0.32, 0.44), // Portal lintel
    ];
    let hero_y = game_terrain.height_at(-1.8, 3.2) + 1.05;
    let g1_y = game_terrain.height_at(2.6, 1.4) + 1.05;
    let g2_y = game_terrain.height_at(-3.8, -0.6) + 1.05;
    let portal_z = -4.2f32;
    let portal_base_y = game_terrain.height_at(0.0, portal_z);
    let game_insts = [
        TemporalInstance { id: 501, mesh: MeshInstance::metal_cube([-1.8, hero_y, 3.2], 1.0, [0.20, 0.56, 0.94]) },
        TemporalInstance { id: 502, mesh: MeshInstance::dielectric([ 2.6, g1_y, 1.4], 1.0, [0.84, 0.22, 0.18], 0.34) },
        TemporalInstance { id: 503, mesh: MeshInstance::dielectric([-3.8, g2_y, -0.6], 1.0, [0.84, 0.22, 0.18], 0.34) },
        TemporalInstance { id: 504, mesh: MeshInstance::dielectric([-2.2, portal_base_y + 2.2, portal_z], 1.0, [0.34, 0.35, 0.40], 0.55) },
        TemporalInstance { id: 505, mesh: MeshInstance::dielectric([ 2.2, portal_base_y + 2.2, portal_z], 1.0, [0.34, 0.35, 0.40], 0.55) },
        TemporalInstance { id: 506, mesh: MeshInstance::dielectric([ 0.0, portal_base_y + 4.6, portal_z], 1.0, [0.38, 0.40, 0.46], 0.48) },
    ];

    // 64 dynamic torch & campfire lights lining the courtyard and arcane portal
    let mut torch_lights = Vec::with_capacity(64);
    for i in 0..64u32 {
        let a = (i as f32 / 64.0) * std::f32::consts::TAU;
        let rad = 3.2 + (i % 4) as f32 * 2.4;
        let lx = a.cos() * rad;
        let lz = a.sin() * rad - 1.5;
        let ly = game_terrain.height_at(lx, lz) + 1.35 + (i % 3) as f32 * 0.25;
        let is_portal = i < 16;
        let col = if is_portal {
            [0.24, 0.85, 1.0, 0.55]
        } else {
            [1.0, 0.52, 0.14, 0.65]
        };
        torch_lights.push(DynamicLightGpu {
            position_radius: [lx, ly, lz, 6.5],
            color_intensity: col,
            normal_area: [0.0; 4],
        });
    }

    // Arcane glass portal inside the stone arch
    let (portal_v, portal_i) =
        make_portal_lens_oit([0.0, portal_base_y + 2.35, portal_z + 0.05], 1.85, 2.05, 0.35, 32, 10);
    let portal_draws = vec![OitGlassDraw {
        vertices: portal_v,
        indices: portal_i,
        color: [0.22, 0.86, 1.0, 0.48],
        ior: 1.54,
        roughness: 0.05,
        dispersion: 0.075,
    }];

    // 32,768 glowing embers rising from the courtyard campfire / portal
    let ember_cfg = GpuParticleConfig {
        count: 32_768,
        emitter_origin: [0.0, portal_base_y + 0.6, 0.2],
        gravity: 0.95, // buoyant rising embers
        wind: [0.55, 0.40, -0.25],
        curl_strength: 1.9,
        floor_y: portal_base_y,
        color_start: [5.0, 2.0, 0.35, 0.95],
        color_end: [0.35, 1.4, 3.2, 0.0],
        size: 0.042,
    };

    let (game_p50, game_p95) = {
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            1920,
            1080,
            &adapter,
            true,
        ))?;
        r.set_indexed_materials(&game_meshes, &vec![None; game_meshes.len()])?;
        r.set_terrain(Some(&game_terrain));
        r.set_foliage(&game_foliage);
        r.set_transparent_draws(portal_draws);
        r.configure_gpu_particles(Some(ember_cfg));
        r.set_dynamic_lights(&torch_lights);
        r.set_restir_gi_enabled(true);
        r.set_restir_candidates(16);
        r.set_tone_map(ToneMap::AcesFilmic);
        let _ = r.set_exposure(0.90);
        r.set_light(Light {
            direction: [0.70, 0.32, -0.62],
            color: [1.0, 0.82, 0.58],
            intensity: 2.85,
        });
        r.set_ibl_intensity(0.58);
        r.set_atmosphere(0.006, 0.11, [0.90, 0.64, 0.44], 0.20, 0.58);
        r.set_volumetric_clouds(VolumetricCloudsConfig {
            coverage: 0.50,
            density: 1.0,
            altitude_m: 1350.0,
            time_s: 22.0,
            wind_xz: [10.0, 4.0],
            silver_lining: 1.35,
            steps: 20,
        });
        r.set_local_fog_volumes(&[LocalFogVolume {
            center: [0.0, portal_base_y + 1.5, portal_z],
            radius: 4.0,
            color: [0.28, 0.76, 1.0],
            density: 0.20,
        }]);
        r.set_cinematic_post(CinematicPostConfig {
            dof_focus_distance: 15.0,
            dof_aperture: seq_frame.aperture,
            motion_blur_strength: 0.0,
            motion_blur_max_px: 12.0,
            ..Default::default()
        });
        r.set_weather_params(2.5, game_weather.surface_wetness, 0.0, 0.55);
        r.set_temporal_scene(cam_game, &game_insts)?;
        for _ in 0..20 {
            r.frame();
        }
        if let Some(dir) = export_dir {
            let rgba = pollster::block_on(r.capture_rgba())?;
            let p = dir.join("05_ai_built_playable_game.png");
            save_rgba_png(&p, 1920, 1080, &rgba)?;
            exported_pngs.push(p.display().to_string());
        }
        measure_renderer_gpu_ms(&mut r, 24)?
    };

    // =========================================================================
    // 6. BC7 GPU Block Texture Compression + `.apak` Bundle Cook Benchmark
    // =========================================================================
    let (bc7_device, bc7_queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("full-bench-bc7-dev"),
            required_features: adapter.features() & wgpu::Features::TEXTURE_COMPRESSION_BC,
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        },
    ))?;

    let tex_w = 1024u32;
    let tex_h = 1024u32;
    let mut proc_rgba = vec![0u8; (tex_w * tex_h * 4) as usize];
    for y in 0..tex_h {
        for x in 0..tex_w {
            let idx = ((y * tex_w + x) * 4) as usize;
            let fx = x as f32 / tex_w as f32;
            let fy = y as f32 / tex_h as f32;
            let wave = ((fx * 18.0).sin() * (fy * 18.0).cos() * 0.5 + 0.5) * 255.0;
            proc_rgba[idx] = ((fx * 255.0) as u8).saturating_add((wave as u8) / 4);
            proc_rgba[idx + 1] = ((fy * 255.0) as u8).saturating_add((wave as u8) / 3);
            proc_rgba[idx + 2] = wave as u8;
            proc_rgba[idx + 3] = 255;
        }
    }
    let raw_bytes = proc_rgba.len();
    let t_bc7 = Instant::now();
    let bc7_bytes_vec = compress_rgba_to_bc7_mode6(tex_w, tex_h, &proc_rgba);
    let bc7_encode_ms = t_bc7.elapsed().as_secs_f64() * 1000.0;
    let bc7_bytes = bc7_bytes_vec.len();
    let vram_reduction_ratio = raw_bytes as f64 / bc7_bytes.max(1) as f64;
    assert!(
        (vram_reduction_ratio - 4.0).abs() < 1e-6,
        "BC7 Mode 6 must achieve exact 4x VRAM reduction, got {vram_reduction_ratio}"
    );

    let t_upload = Instant::now();
    let (_bc7_tex, uploaded_fmt) =
        upload_bc7_texture_or_fallback(&bc7_device, &bc7_queue, tex_w, tex_h, &proc_rgba);
    let _ = bc7_device.poll(wgpu::PollType::wait_indefinitely());
    let bc7_upload_ms = t_upload.elapsed().as_secs_f64() * 1000.0;

    let t_apak = Instant::now();
    let mut writer = ApakWriter::new();
    writer.add_entry("textures/albedo_1024.bc7", &bc7_bytes_vec);
    writer.add_entry("meta/manifest.json", br#"{"engine":"aether","version":1}"#);
    writer.add_entry("terrain/height_sample.bin", bytemuck::cast_slice(&terrain.heights));
    let pak_bytes = writer.finish();
    let reader = ApakReader::open(&pak_bytes).map_err(std::io::Error::other)?;
    reader.verify_all().map_err(std::io::Error::other)?;
    let roundtrip_bc7 = reader
        .get("textures/albedo_1024.bc7")
        .map_err(std::io::Error::other)?
        .ok_or("missing BC7 entry in APAK bundle")?;
    let apak_roundtrip_ok = roundtrip_bc7 == bc7_bytes_vec.as_slice();
    let apak_cook_verify_ms = t_apak.elapsed().as_secs_f64() * 1000.0;

    Ok(json!({
        "backend": label,
        "adapter": info.name,
        "exported_showcase_pngs": exported_pngs,
        "terrain_foliage_65k": terrain_res,
        "gpu_particles_262k_and_water_wakes": {
            "resolutions": particles_res,
            "water_wake_sim_64x64": {
                "steps": 24,
                "cpu_total_ms": wake_24_steps_ms,
                "center_height_m": wake_center_h,
                "buoyancy_force_n": wake_buoyancy
            }
        },
        "oit_glass_refraction_1080p": {
            "resolution": "1920x1080",
            "glass_layers": 3,
            "median_gpu_ms": oit_p50,
            "p95_gpu_ms": oit_p95,
            "fps_p50": 1000.0 / oit_p50.max(1e-4)
        },
        "restir_albedo_1024_lights_1080p": {
            "resolution": "1920x1080",
            "dynamic_lights": 1024,
            "albedo_mrt_enabled": true,
            "median_gpu_ms": restir_p50,
            "p95_gpu_ms": restir_p95,
            "fps_p50": 1000.0 / restir_p50.max(1e-4)
        },
        "ai_built_playable_game_1080p": {
            "resolution": "1920x1080",
            "foliage_instances": game_foliage.len(),
            "dynamic_torch_lights": torch_lights.len(),
            "ember_particles": ember_cfg.count,
            "portal_oit_layers": 1,
            "median_gpu_ms": game_p50,
            "p95_gpu_ms": game_p95,
            "fps_p50": 1000.0 / game_p50.max(1e-4)
        },
        "bc7_and_apak_asset_cook": {
            "texture_resolution": [tex_w, tex_h],
            "raw_rgba_bytes": raw_bytes,
            "bc7_bytes": bc7_bytes,
            "vram_reduction_ratio": vram_reduction_ratio,
            "bc7_encode_ms": bc7_encode_ms,
            "bc7_upload_ms": bc7_upload_ms,
            "uploaded_gpu_format": format!("{uploaded_fmt:?}"),
            "apak_bundle_bytes": pak_bytes.len(),
            "apak_entries": reader.len(),
            "apak_roundtrip_verified": apak_roundtrip_ok,
            "apak_cook_verify_ms": apak_cook_verify_ms
        }
    }))
}

// ============================================================================
// 7. Full AAA CPU Gameplay Tick Benchmark (100 iterations median/p95 ms & Hz)
// ============================================================================

fn bench_cpu_gameplay_tick() -> serde_json::Value {
    let dt = 1.0 / 60.0f32;

    // 7.1: 1,000-node SceneGraph hierarchy
    let mut scene = SceneGraph::new();
    let root = scene.spawn("WorldRoot");
    let mut prev_id = root;
    for i in 1..1000u32 {
        let id = scene.spawn(format!("Node_{i}"));
        let parent = if i % 10 == 0 { root } else { prev_id };
        scene.reparent(id, Some(parent));
        scene.set_local_transform(
            id,
            Vec3::new((i % 16) as f32 * 0.5, 0.25, (i / 16) as f32 * 0.5),
            Quat::from_rotation_y(i as f32 * 0.01),
            Vec3::ONE,
        );
        prev_id = id;
    }

    // 7.2: 20-node LogicGraph Blueprint
    let mut logic = LogicGraph::new();
    logic.add_node(0, LogicNodeKind::OnTick);
    logic.add_node(1, LogicNodeKind::SetVar("energy".into(), 50.0));
    logic.add_edge(0, 1, None);
    for n in 2..16u32 {
        let kind = match n % 3 {
            0 => LogicNodeKind::MathOp { op: MathOpKind::Add, rhs: 2.5 },
            1 => LogicNodeKind::MathOp { op: MathOpKind::Mul, rhs: 1.01 },
            _ => LogicNodeKind::GetVar("energy".into()),
        };
        logic.add_node(n, kind);
        logic.add_edge(n - 1, n, None);
    }
    logic.add_node(16, LogicNodeKind::Compare { op: CompareOp::Gt, rhs: 10.0 });
    logic.add_edge(15, 16, None);
    logic.add_node(17, LogicNodeKind::Branch);
    logic.add_edge(16, 17, None);
    logic.add_node(18, LogicNodeKind::ApplyImpulse { entity: 1, impulse: [0.0, 4.0, 1.0] });
    logic.add_node(19, LogicNodeKind::EmitEvent("tick_complete".into()));
    logic.add_edge(17, 18, Some(true));
    logic.add_edge(18, 19, None);
    let mut logic_ctx = LogicContext::default();

    // 7.3: JointSolver with 64 ragdoll/hinge constraints
    let mut solver = JointSolver::new(Vec3::new(0.0, -9.81, 0.0));
    for chain in 0..8usize {
        let base_x = chain as f32 * 2.5;
        let anchor = solver.add_body(Vec3::new(base_x, 6.0, 0.0), 0.0);
        let mut prev = anchor;
        for link in 0..8usize {
            let cur = solver.add_body(Vec3::new(base_x, 6.0 - (link + 1) as f32 * 0.45, 0.0), 1.5);
            let kind = if link % 2 == 0 {
                JointKind::Distance { rest_len: 0.45 }
            } else {
                JointKind::Hinge {
                    axis: Vec3::Z,
                    min_angle: -1.1,
                    max_angle: 1.1,
                }
            };
            solver.add_joint(JointConstraint {
                body_a: prev,
                body_b: cur,
                anchor_a: Vec3::ZERO,
                anchor_b: Vec3::ZERO,
                kind,
            });
            prev = cur;
        }
    }

    // 7.4: 4-wheel VehicleRig
    let mut vehicle = VehicleRig::new(Vec3::new(0.0, 0.85, 0.0));
    vehicle.throttle = 0.65;
    vehicle.steer_angle = 0.12;

    // 7.5: CharacterController + CCD sweep
    let mut controller = CharacterController::new(Vec3::new(0.0, 1.0, 0.0));
    let obstacles = vec![
        ObstacleAabb { min: Vec3::new(-40.0, -1.0, -40.0), max: Vec3::new(40.0, 0.0, 40.0) },
        ObstacleAabb { min: Vec3::new(2.0, 0.0, -1.0), max: Vec3::new(3.5, 0.35, 1.0) },
        ObstacleAabb { min: Vec3::new(-4.0, 0.0, 2.0), max: Vec3::new(-2.0, 2.5, 4.0) },
    ];

    // 7.6: MorphTargetRig (52 FACS channels, 2,000 vertices) + phoneme lip-sync
    let mut morph_rig = MorphTargetRig::new();
    let vert_count = 2_000usize;
    let base_pos: Vec<Vec3> = (0..vert_count)
        .map(|i| Vec3::new((i % 50) as f32 * 0.02, (i / 50) as f32 * 0.02, 0.0))
        .collect();
    let base_nrm = vec![Vec3::Z; vert_count];
    for ch in 0..52usize {
        let deltas: Vec<(usize, Vec3, Vec3)> = (0..24)
            .map(|k| {
                let vi = (ch * 37 + k * 7) % vert_count;
                (vi, Vec3::new(0.0, 0.008, 0.004), Vec3::new(0.0, 0.05, 0.0))
            })
            .collect();
        morph_rig.add_target(MorphTarget { channel: ch, deltas });
        morph_rig.set_weight(ch, if ch % 4 == 0 { 0.35 } else { 0.0 });
    }
    let phonemes = [(0.1, 'A'), (0.3, 'O'), (0.5, 'E'), (0.7, 'M'), (0.9, 'U')];

    // 7.7: 100 BehaviorTrees + AiPerception
    let mut bts: Vec<(BehaviorTree, Blackboard, AiPerception)> = (0..100)
        .map(|i| {
            let tree = BehaviorTree::new(BtNode::Selector(vec![
                BtNode::Sequence(vec![
                    BtNode::Condition("target_visible".into()),
                    BtNode::Action("engage".into()),
                ]),
                BtNode::Action("patrol".into()),
            ]));
            let mut bb = Blackboard::default();
            bb.bools.insert("target_visible".into(), i % 3 == 0);
            let perc = AiPerception::new(SensorConfig::default());
            (tree, bb, perc)
        })
        .collect();
    let ai_candidates: Vec<(u32, Vec3)> = (0..8)
        .map(|i| (i, Vec3::new(i as f32 * 3.0, 0.0, 6.0)))
        .collect();
    let ai_sounds = [(1u32, Vec3::new(2.0, 0.0, 4.0), 0.9f32)];

    // 7.8: HrtfSpatializer + AcousticWorld + AudioMixer VO ducking + IMA-ADPCM
    let hrtf = HrtfSpatializer::new(48_000.0);
    let mut acoustic = AcousticWorld::default();
    acoustic.add_zone(ReverbZone::new(Vec3::ZERO, 30.0, 0.62, 0.32));
    let mut mixer = AudioMixer::new();
    mixer.set_bus_gain(MixerBus::Music, 0.8);
    let mono_block: Vec<f32> = (0..256).map(|i| (i as f32 * 0.09).sin() * 0.4).collect();
    let voice_block: Vec<f32> = (0..256).map(|i| (i as f32 * 0.14).sin() * 0.35).collect();
    let music_block: Vec<f32> = (0..256).map(|i| (i as f32 * 0.05).cos() * 0.25).collect();
    let ui_block = vec![0.0f32; 256];
    let pcm_i16: Vec<i16> = mono_block.iter().map(|&s| (s * 32000.0) as i16).collect();

    // 7.9: 64-player ETAS v12 ActorDelta replication + kinematics + lag-comp rewind
    let mut rep_world = ReplicatedWorldState::new(1);
    let mut lag_comp = LagCompHistory::new(32);
    let mut prev_players: Vec<ReplicatedActor> = Vec::with_capacity(64);
    for pid in 1..=64u32 {
        let mut ent = ReplicatedActor::new_player(
            pid,
            pid,
            Vec3::new((pid % 8) as f32 * 4.0, 0.0, (pid / 8) as f32 * 4.0),
        );
        ent.vel_mms = meters_to_mm(Vec3::new(1.2, 0.0, 0.4));
        rep_world.actors.insert(pid, ent);
        prev_players.push(ent);
    }

    // 7.10: Sequencer + UiLayoutEngine
    let mut seq = Sequencer::new();
    seq.camera_keys = vec![
        CameraKeyframe { time: 0.0, pos: Vec3::new(0.0, 3.0, 10.0), target: Vec3::ZERO, fov_deg: 55.0, aperture: 2.8 },
        CameraKeyframe { time: 5.0, pos: Vec3::new(4.0, 4.0, 8.0), target: Vec3::Y, fov_deg: 50.0, aperture: 2.2 },
    ];
    seq.transform_tracks.push(TransformTrack {
        entity_id: 1,
        keyframes: vec![
            TransformKeyframe { time: 0.0, pos: Vec3::ZERO, rot: Quat::IDENTITY, scale: Vec3::ONE },
            TransformKeyframe { time: 5.0, pos: Vec3::new(5.0, 0.0, -3.0), rot: Quat::from_rotation_y(1.2), scale: Vec3::ONE },
        ],
    });
    seq.weather_cues.push(WeatherCue { time: 0.0, preset: "PartlyCloudy".into() });
    seq.audio_cues.push(AudioCue { time: 1.0, clip: "ambient_wind".into(), volume: 0.7 });
    seq.event_cues.push(EventCue { time: 2.0, name: "wave_start".into() });

    let mut ui = UiLayoutEngine::new();
    ui.add_node(UiNode {
        id: 1,
        kind: UiNodeKind::Panel,
        anchor: Anchor::TopLeft,
        offset: [24.0, 24.0],
        size: [320.0, 80.0],
        color: [0.08, 0.10, 0.14, 0.85],
        focusable: false,
        visible: true,
    });
    ui.add_node(UiNode {
        id: 2,
        kind: UiNodeKind::ProgressBar { value: 0.82 },
        anchor: Anchor::TopLeft,
        offset: [36.0, 44.0],
        size: [280.0, 18.0],
        color: [0.22, 0.86, 0.42, 1.0],
        focusable: false,
        visible: true,
    });
    ui.add_node(UiNode {
        id: 3,
        kind: UiNodeKind::InventoryGrid { cols: 6, rows: 3, slot_px: 48.0 },
        anchor: Anchor::BottomRight,
        offset: [-24.0, -24.0],
        size: [300.0, 160.0],
        color: [0.12, 0.14, 0.18, 0.88],
        focusable: true,
        visible: true,
    });

    // Run 100 full gameplay ticks and measure each tick individually
    let iterations = 100u32;
    let mut tick_ms = Vec::with_capacity(iterations as usize);
    let mut last_quads = 0usize;
    let mut last_adpcm_bytes = 0usize;
    let mut last_replayed = 0usize;
    let mut last_ccd_hits = 0u32;

    for iter in 1..=iterations {
        let t0 = Instant::now();
        let sim_t = iter as f32 * dt;

        // 1. SceneGraph
        scene.set_local_transform(
            root,
            Vec3::new(sim_t.sin() * 0.2, 0.0, 0.0),
            Quat::from_rotation_y(sim_t * 0.1),
            Vec3::ONE,
        );
        scene.propagate_transforms();

        // 2. LogicGraph
        logic_ctx.actions.clear();
        logic_ctx.events.clear();
        let _executed = logic.execute_event(&LogicTrigger::Tick, &mut logic_ctx);

        // 3. JointSolver (64 constraints)
        solver.step(dt, 4);

        // 4. VehicleRig
        vehicle.step(dt, |_x, _z| 0.0);

        // 5. CharacterController + CCD
        let _disp = controller.move_and_slide(Vec3::new(0.08, -0.05, 0.04), dt, &obstacles, Vec3::ZERO);
        if ccd_sweep_sphere(
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
            0.35,
            Vec3::Y,
            0.0,
        )
        .is_some()
        {
            last_ccd_hits += 1;
        }

        // 6. MorphTargetRig (52 FACS, 2,000 verts) + lip-sync
        morph_rig.lip_sync_from_phonemes(&phonemes, sim_t % 1.0);
        let (_mp, _mn) = morph_rig.apply_morphs(&base_pos, &base_nrm);

        // 7. 100 BehaviorTrees + AiPerception
        for (idx, (bt, bb, perc)) in bts.iter_mut().enumerate() {
            bb.executed_actions.clear();
            let obs_pos = Vec3::new((idx % 10) as f32 * 2.0, 0.0, (idx / 10) as f32 * 2.0);
            perc.update(obs_pos, Vec3::Z, &ai_candidates, &ai_sounds, dt);
            let _st = bt.tick(dt, bb);
        }

        // 8. Acoustics + HRTF + AudioMixer VO ducking + IMA-ADPCM
        let rev = acoustic.process_source(Vec3::new(4.0, 1.5, 2.0), 0.15, &mono_block);
        let _stereo = hrtf.spatialize_mono_to_stereo(&rev, 0.35, 4.5);
        let _mix = mixer.mix_frame(&rev, &voice_block, &music_block, &ui_block);
        let adpcm = encode_ima_adpcm(&pcm_i16);
        last_adpcm_bytes = adpcm.len();

        // 9. 64-player ETAS v12 ActorDelta replication + kinematics + lag-comp rewind
        let inp = PlayerInputCmd {
            tick: iter,
            move_x: 0.5,
            move_z: 1.0,
            ..Default::default()
        };
        for prev_slot in prev_players.iter_mut().take(64) {
            let mut cur = *prev_slot;
            step_player_kinematics(&mut cur, &inp, dt, 6.0);
            let applied = ActorDelta::encode_diff(prev_slot, &cur)
                .map_or(cur, |d| d.apply(prev_slot));
            rep_world.actors.insert(applied.entity_id, applied);
            *prev_slot = applied;
        }
        lag_comp.record(iter, u64::from(iter) * 16, &rep_world);
        if iter >= 3 {
            last_replayed = 1;
            let _rewound = lag_comp.raycast_rewound(
                1,
                Vec3::new(0.2, 0.9, 0.4),
                Vec3::Z,
                50.0,
                u64::from(iter) * 16,
                32.0,
            );
        }

        // 10. Sequencer + UiLayoutEngine
        let _sf = seq.evaluate(sim_t % 5.0);
        let quads = ui.layout(1920.0, 1080.0);
        last_quads = quads.len();

        tick_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    let (median_ms, p95_ms) = percentile_stats(&mut tick_ms);
    json!({
        "iterations": iterations,
        "scene_graph_nodes": scene.len(),
        "logic_graph_nodes": logic.nodes.len(),
        "joint_constraints": solver.joints.len(),
        "morph_channels": 52,
        "morph_vertices": vert_count,
        "behavior_trees": bts.len(),
        "net_players": 64,
        "ui_quads": last_quads,
        "adpcm_encoded_bytes": last_adpcm_bytes,
        "net_replayed_inputs": last_replayed,
        "ccd_hits": last_ccd_hits,
        "median_cpu_ms": median_ms,
        "p95_cpu_ms": p95_ms,
        "tick_hz_capacity": 1000.0 / median_ms.max(1e-4)
    })
}

// ============================================================================
// CLI Entrypoint
// ============================================================================

fn parse_args() -> (String, PathBuf) {
    let args: Vec<String> = std::env::args().collect();
    let mut backend = "both".to_string();
    let mut out_dir = std::env::var_os("AETHER_EVIDENCE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/evidence"))
        .join("full-engine-showcase");
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--backend" if i + 1 < args.len() => {
                backend = args[i + 1].to_ascii_lowercase();
                i += 2;
            }
            "--out-dir" if i + 1 < args.len() => {
                out_dir = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            _ => {
                i += 1;
            }
        }
    }
    (backend, out_dir)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (backend_arg, out_dir) = parse_args();
    fs::create_dir_all(&out_dir)?;

    let cpu = bench_cpu_gameplay_tick();

    let backends_to_run: Vec<(&str, wgpu::Backends, &str)> = match backend_arg.as_str() {
        "dx12" => vec![("dx12", wgpu::Backends::DX12, "Dx12")],
        "vulkan" => vec![("vulkan", wgpu::Backends::VULKAN, "Vulkan")],
        _ => vec![
            ("dx12", wgpu::Backends::DX12, "Dx12"),
            ("vulkan", wgpu::Backends::VULKAN, "Vulkan"),
        ],
    };

    for (idx, (slug, wgpu_backend, label)) in backends_to_run.iter().enumerate() {
        // Export the 5 showcase PNGs on the first backend run (DX12 in `both`, or whichever single backend was requested)
        let export_png_dir = if idx == 0 { Some(out_dir.as_path()) } else { None };
        let gpu = bench_gpu_backend(*wgpu_backend, label, export_png_dir)?;
        let report = json!({
            "suite": "aether_full_engine_benchmark",
            "backend": slug,
            "gpu": gpu,
            "cpu_aaa_gameplay_tick": cpu
        });

        let json_path = out_dir.join(format!("full_engine_benchmark_{slug}.json"));
        fs::write(&json_path, serde_json::to_string_pretty(&report)?)?;

        println!("=== Aether Full-Engine Benchmark ({label}) ===");
        println!("Report written to: {}", json_path.display());
        println!("{}", serde_json::to_string_pretty(&report)?);
    }

    Ok(())
}
