//! Aether Engine AAAA Photorealistic Graphics, Virtualized Meshlets, ReSTIR DI/GI,
//! Dynamic Motion/Animation/Weather, and Cross-Platform Stress-Test & Benchmark Suite.
//!
//! Runs real GPU compute + rasterization + hardware ray tracing benchmarks on DX12 and Vulkan:
//!   1. Aether MicroMesh (10.48M+ virtualized triangles) — Boundary-locked QEM DAG LOD + Frustum +
//!      Normal-Cone + Hi-Z Depth-Pyramid Occlusion Culling + single-call indirect rasterization
//!   2. Aether ReSTIR DI/GI + 4-Cascade World Radiance Cache (1,024 dynamic lights)
//!   3. Integrated Unified Render Graph Showcase @ 1080p:
//!      - Photoreal Materials (SSS Skin/Wax/Foliage, Marschner Hair, Animated Water + Caustics, Clearcoat)
//!      - Dynamic Weather Storm (Thunderstorm Rain Wetness + Snow Accumulation + Volumetric Clouds)
//!      - True Per-Object Motion Blur (moving hero objects on a locked camera)
//!      - Integrated MicroMesh + Hi-Z & Integrated 1,024-Light HW RT ReSTIR DI/GI inside `Renderer`
//!   4. Real-Life Motion, IK, Inertialization, Motion Matching, Verlet Hair/Cloth & Thunderstorm Weather
//!   5. Cross-Platform 12-Target Budget & Dynamic Resolution Governor check (SIMULATED on the desktop GPU, not measured on those targets)
//!
//! Exports 1920x1080 showcase PNGs to `target/evidence/aaaa-showcase/` (or `$AETHER_EVIDENCE_DIR/aaaa-showcase/`).

use aether_core::{
    solve_fabrik, solve_two_bone_ik, ClothGrid, Inertializer, JointPose, MotionDatabase,
    MotionFeature, VerletChain, WeatherPreset, WeatherSystem,
};
use aether_render::{
    build_meshlet_dag, generate_displaced_icosphere, Camera, CinematicPostConfig, DynamicLightGpu,
    FrameBudgetGovernor, IndexedMesh, Light, LocalFogVolume, MaterialExtras, MeshInstance,
    MeshletGpuEngine, MeshletInstanceGpu, ParticleGpu, PlatformTarget, ProjectedDecal, Renderer,
    RestirGiEngine, SurfaceSampleGpu, TemporalInstance, ToneMap, Vertex, VolumetricCloudsConfig,
};
use glam::{Quat, Vec3};
use serde_json::json;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn save_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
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

fn make_floor_mesh(half_size: f32, y: f32) -> IndexedMesh {
    let verts = vec![
        Vertex { position: [-half_size, y, -half_size], normal: [0.0, 1.0, 0.0] },
        Vertex { position: [-half_size, y,  half_size], normal: [0.0, 1.0, 0.0] },
        Vertex { position: [ half_size, y,  half_size], normal: [0.0, 1.0, 0.0] },
        Vertex { position: [ half_size, y, -half_size], normal: [0.0, 1.0, 0.0] },
    ];
    let indices = vec![0, 1, 2, 0, 2, 3];
    IndexedMesh {
        vertices: verts,
        indices,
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

fn bench_backend(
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

    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("aaaa-bench-dev"),
        required_features: adapter.features() & wgpu::Features::MULTI_DRAW_INDIRECT_COUNT,
        required_limits: wgpu::Limits::default(),
        ..Default::default()
    }))?;

    let mut exported_pngs: Vec<String> = Vec::new();

    // =========================================================================
    // 1. Aether MicroMesh (Virtualized Micropolygon DAG — 10,485,760 Triangles!)
    //    Boundary-locked QEM + Frustum + Normal-Cone + Hi-Z Occlusion Culling
    // =========================================================================
    let t_dag = Instant::now();
    // 64 x 128 UV-sphere = 16,384 triangles per displaced rock/foliage asset.
    let (sphere_v, sphere_i) = generate_displaced_icosphere(64, 128, 1.0, 0.085);
    let dag = build_meshlet_dag(&sphere_v, &sphere_i, 5);
    let dag_build_ms = t_dag.elapsed().as_secs_f64() * 1000.0;

    // 640 instances spread across a sunlit rocky/foliage canyon (16,384 * 640 = 10,485,760 virtualized tris!).
    let mut meshlet_insts = Vec::with_capacity(640);
    for i in 0..640u32 {
        let gx = (i % 32) as f32 - 15.5;
        let gz = (i / 32) as f32 - 4.0;
        let x = gx * 3.8 + ((i as f32 * 1.7).sin()) * 0.85;
        let z = -gz * 5.8;
        let canyon_wall = (gx.abs() * 0.14).powf(1.5) * 2.2;
        let y = ((gx * 0.35).sin() * (gz * 0.25).cos()) * 1.4 + canyon_wall - 1.2;
        let is_foliage = i % 3 == 0;
        let albedo = if is_foliage {
            [0.24, 0.50, 0.20]
        } else if i % 5 == 0 {
            [0.58, 0.48, 0.38]
        } else {
            [0.46, 0.43, 0.41]
        };
        meshlet_insts.push(MeshletInstanceGpu::from_instance(
            &MeshInstance::dielectric(
                [x, y, z],
                1.35 + (i % 4) as f32 * 0.22,
                albedo,
                if is_foliage { 0.62 } else { 0.74 },
            ),
            1.0,
            if is_foliage { 1.0 } else { 0.0 },
        ));
    }

    let cam_valley = Camera {
        eye: [0.0, 4.2, 8.5],
        target: [0.0, 0.8, -42.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 54.0,
        znear: 0.1,
        zfar: 400.0,
    };
    let sun = Light {
        direction: [0.52, 0.78, 0.34],
        color: [1.0, 0.94, 0.84],
        intensity: 3.4,
    };

    let mut meshlet_res = serde_json::Map::new();
    for (res_name, w, h) in [("1080p", 1920u32, 1080u32), ("4k", 3840u32, 2160u32)] {
        let engine = MeshletGpuEngine::new(&device, &dag, &meshlet_insts, w, h)?;
        // Prime frame 1 (populates Hi-Z) and measure frame 2 (active Hi-Z occlusion culling!).
        let _ = engine.cull_and_render(&device, &queue, cam_valley, sun, 1.5, [1.2, 0.15, 0.12, 0.6])?;
        let stats = engine.cull_and_render(&device, &queue, cam_valley, sun, 1.5, [1.2, 0.15, 0.12, 0.6])?;

        if res_name == "1080p" {
            if let Some(dir) = export_dir {
                let rgba = engine.capture_rgba(&device, &queue)?;
                let p = dir.join("04_micromesh_10m_landscape.png");
                save_rgba_png(&p, w, h, &rgba)?;
                exported_pngs.push(p.display().to_string());
            }
        }

        let use_gpu_driven = device
            .features()
            .contains(wgpu::Features::MULTI_DRAW_INDIRECT_COUNT);

        for f in 0..8 {
            if use_gpu_driven {
                engine.cull_and_render_gpu_driven(&device, &queue, cam_valley, sun, 1.5, [f as f32 * 0.016, 0.15, 0.12, 0.6]);
            } else {
                let _ = engine.cull_and_render(&device, &queue, cam_valley, sun, 1.5, [f as f32 * 0.016, 0.15, 0.12, 0.6])?;
            }
        }
        let _ = device.poll(wgpu::PollType::wait_indefinitely());

        let frames = 30u32;
        let t0 = Instant::now();
        for f in 0..frames {
            if use_gpu_driven {
                engine.cull_and_render_gpu_driven(&device, &queue, cam_valley, sun, 1.5, [f as f32 * 0.016, 0.15, 0.12, 0.6]);
            } else {
                let _ = engine.cull_and_render(&device, &queue, cam_valley, sun, 1.5, [f as f32 * 0.016, 0.15, 0.12, 0.6])?;
            }
        }
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / f64::from(frames);
        let virt_tris = engine.virtualized_triangles();
        let reduction_pct = 100.0 * (1.0 - (stats.visible_triangles as f64 / virt_tris.max(1) as f64));
        meshlet_res.insert(
            res_name.into(),
            json!({
                "virtualized_triangles": virt_tris,
                "rendered_triangles": stats.visible_triangles,
                "triangle_reduction_pct": reduction_pct,
                "visible_meshlets": stats.visible_meshlets,
                "frustum_culled": stats.frustum_culled,
                "cone_culled": stats.cone_culled,
                "lod_culled": stats.lod_culled,
                "occlusion_culled_hiz": stats.occlusion_culled,
                "lod0_drawn": stats.lod0_drawn,
                "lod_coarse_drawn": stats.lod_coarse_drawn,
                "gpu_driven_single_indirect": use_gpu_driven,
                "frame_ms": ms,
                "fps": 1000.0 / ms.max(1e-4)
            }),
        );
    }

    // Continuous zoom sweep (pop-free LOD curve check: 50m -> 10m).
    let zoom_eng = MeshletGpuEngine::new(&device, &dag, &meshlet_insts[..64], 1280, 720)?;
    let mut zoom_tris = Vec::new();
    for step in 0..5 {
        let z = 50.0 - step as f32 * 10.0;
        let c = Camera {
            eye: [0.0, 2.0, z],
            target: [0.0, 0.0, -10.0],
            ..cam_valley
        };
        zoom_eng.reset_hiz();
        let st = zoom_eng.cull_and_render(&device, &queue, c, sun, 1.5, [0.0; 4])?;
        zoom_tris.push(st.visible_triangles);
    }

    // =========================================================================
    // 2. Aether ReSTIR DI/GI + 4-Cascade World Radiance Cache (1,024 Dynamic Lights)
    // =========================================================================
    let rw = 1280u32;
    let rh = 720u32;
    let mut surfaces = Vec::with_capacity((rw * rh) as usize);
    for y in 0..rh {
        for x in 0..rw {
            let wx = (x as f32 / rw as f32 - 0.5) * 32.0;
            let wz = (y as f32 / rh as f32 - 0.5) * 32.0;
            surfaces.push(SurfaceSampleGpu {
                pos_depth: [wx, 0.0, wz, 12.0],
                normal_roughness: [0.0, 1.0, 0.0, 0.45],
                albedo_metallic: [0.76, 0.74, 0.70, 0.0],
            });
        }
    }
    let mut dlights = Vec::with_capacity(1024);
    for i in 0..1024u32 {
        let gx = (i % 32) as f32 / 31.0 - 0.5;
        let gz = (i / 32) as f32 / 31.0 - 0.5;
        dlights.push(DynamicLightGpu {
            position_radius: [gx * 30.0, 1.5 + (i % 4) as f32 * 0.3, gz * 30.0, 6.0],
            color_intensity: [
                0.5 + 0.5 * ((i as f32 * 0.31).sin()),
                0.5 + 0.5 * ((i as f32 * 0.57 + 1.5).sin()),
                0.5 + 0.5 * ((i as f32 * 0.79 + 3.1).sin()),
                3.5,
            ],
            normal_area: if i % 8 == 0 { [0.0, -1.0, 0.0, 0.5] } else { [0.0; 4] },
        });
    }
    let mut restir = RestirGiEngine::new(&device, rw, rh, &dlights, &surfaces)?;
    for _ in 0..8 {
        restir.step(&device, &queue, [0.0, 6.0, 12.0], 16, true);
    }
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let t_restir = Instant::now();
    let restir_frames = 30u32;
    for _ in 0..restir_frames {
        restir.step(&device, &queue, [0.0, 6.0, 12.0], 16, true);
    }
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let restir_ms = t_restir.elapsed().as_secs_f64() * 1000.0 / f64::from(restir_frames);

    // =========================================================================
    // 3. Full Unified Renderer AAAA Photoreal Showcase @ 1080p
    //    (Materials, Clouds, Local Fog, Decals, DoF, Weather, Per-Object Motion Blur,
    //     Integrated MicroMesh + Hi-Z, and Integrated 1,024-Light HW RT ReSTIR DI/GI!)
    // =========================================================================
    let mut renderer = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
        1920,
        1080,
        &adapter,
        true,
    ))?;
    let floor = make_floor_mesh(24.0, 0.0);
    let (sv_smooth, si_smooth) = generate_displaced_icosphere(32, 64, 0.72, 0.0);
    let (sv_organic, si_organic) = generate_displaced_icosphere(32, 64, 0.72, 0.032);
    let smooth_sphere = IndexedMesh { vertices: sv_smooth, indices: si_smooth, emission: [0.0; 3] };
    let organic_sphere = IndexedMesh { vertices: sv_organic, indices: si_organic, emission: [0.0; 3] };
    let water_pool = make_floor_mesh(1.55, 0.02);

    let meshes = vec![
        floor.clone(),
        smooth_sphere.clone(),  // 1: SSS Skin
        smooth_sphere.clone(),  // 2: SSS Amber Wax
        organic_sphere.clone(), // 3: SSS Foliage
        smooth_sphere.clone(),  // 4: Marschner Hair
        smooth_sphere.clone(),  // 5: Animated Water + Caustics
        smooth_sphere.clone(),  // 6: Clearcoat Crimson Car Paint
        water_pool,             // 7: Animated Caustics Water Basin under Water Sphere
    ];
    let mats = vec![None; meshes.len()];
    let extras = vec![
        MaterialExtras::default(),
        MaterialExtras::skin(),
        MaterialExtras::wax(),
        MaterialExtras::foliage(),
        MaterialExtras::strand_hair(),
        MaterialExtras::water(),
        MaterialExtras::car_paint(),
        MaterialExtras::water(),
    ];
    renderer.set_indexed_materials_with_extras(&meshes, &mats, &extras)?;
    renderer.set_micromesh_enabled(true);
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    renderer.set_tone_map(ToneMap::AcesFilmic);
    let _ = renderer.set_exposure(0.82);
    renderer.set_light(Light {
        direction: [0.76, 0.42, 0.48],
        color: [1.0, 0.90, 0.76],
        intensity: 2.35,
    });
    let _ = renderer.set_sun_angular_radius(2.2);
    renderer.set_ibl_intensity(0.68);
    renderer.set_ray_traced_skylight_samples(4)?;
    renderer.set_ray_traced_reflections(2)?;
    renderer.set_ray_traced_gi(true)?;
    renderer.set_rt_denoise(0.45);
    renderer.set_rcas_sharpness(0.30);
    renderer.set_atmosphere(0.008, 0.12, [0.54, 0.66, 0.84], 0.18, 0.55);
    renderer.set_volumetric_clouds(VolumetricCloudsConfig {
        coverage: 0.54,
        density: 1.05,
        altitude_m: 1200.0,
        time_s: 14.0,
        wind_xz: [10.0, 4.0],
        silver_lining: 1.25,
        steps: 22,
    });
    renderer.set_local_fog_volumes(&[
        LocalFogVolume {
            center: [-4.2, 0.9, -2.8],
            radius: 2.6,
            color: [0.72, 0.80, 0.94],
            density: 0.24,
        },
        LocalFogVolume {
            center: [4.2, 0.9, -2.8],
            radius: 2.4,
            color: [0.98, 0.72, 0.46],
            density: 0.22,
        },
    ]);
    renderer.set_decals(&[ProjectedDecal {
        center: [0.0, 0.0, 1.55],
        radius: 0.85,
        normal: [0.0, 1.0, 0.0],
        opacity: 0.88,
        color: [1.0, 0.34, 0.06],
        emissive: 1.05,
    }]);
    renderer.set_cinematic_post(CinematicPostConfig {
        dof_focus_distance: 7.4,
        dof_aperture: 1.8,
        motion_blur_strength: 0.0,
        motion_blur_max_px: 14.0,
        ..Default::default()
    });
    renderer.set_weather_params(2.5, 0.05, 0.0, 0.35);

    let showcase_insts = [
        TemporalInstance { id: 100, mesh: MeshInstance::dielectric([ 0.0,  0.0,  0.0], 1.0, [0.18, 0.18, 0.19], 0.34) },
        TemporalInstance { id: 1,   mesh: MeshInstance::dielectric([-4.3,  0.74, -0.2], 1.0, [0.72, 0.46, 0.36], 0.42) },
        TemporalInstance { id: 2,   mesh: MeshInstance::dielectric([-2.58, 0.74, -0.05], 1.0, [0.85, 0.58, 0.22], 0.30) },
        TemporalInstance { id: 3,   mesh: MeshInstance::dielectric([-0.86, 0.74,  0.0], 1.0, [0.14, 0.46, 0.12], 0.54) },
        TemporalInstance { id: 4,   mesh: MeshInstance::dielectric([ 0.86, 0.74,  0.0], 1.0, [0.24, 0.13, 0.07], 0.32) },
        TemporalInstance { id: 5,   mesh: MeshInstance::dielectric([ 2.58, 0.74, -0.05], 1.0, [0.05, 0.28, 0.48], 0.05) },
        TemporalInstance { id: 6,   mesh: MeshInstance::metal_cube([ 4.3,  0.74, -0.2], 1.0, [0.76, 0.06, 0.08]) },
        TemporalInstance { id: 7,   mesh: MeshInstance::dielectric([ 2.58, 0.0,  -0.05], 1.0, [0.04, 0.24, 0.42], 0.04) },
    ];
    let cam_show = Camera {
        eye: [0.0, 2.05, 7.6],
        target: [0.0, 0.90, -0.3],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 46.0,
        znear: 0.1,
        zfar: 200.0,
    };
    renderer.set_temporal_scene(cam_show, &showcase_insts)?;
    for _ in 0..16 {
        renderer.frame();
    }
    let integrated_mm_stats = renderer.micromesh_stats()?;

    // Export Showcase 01: Photoreal Materials + Volumetric Clouds + Local Fog + Projected Decal + Bokeh DoF
    if let Some(dir) = export_dir {
        let rgba = pollster::block_on(renderer.capture_rgba())?;
        let p = dir.join("01_photoreal_materials_atmosphere.png");
        save_rgba_png(&p, 1920, 1080, &rgba)?;
        exported_pngs.push(p.display().to_string());
    }

    // Export Showcase 02: Dynamic Weather Storm (Thunderstorm Wetness + Snow Accumulation + Rain Particles)
    if let Some(dir) = export_dir {
        let mut storm = WeatherSystem::from_preset(WeatherPreset::Thunderstorm);
        for _ in 0..60 {
            storm.step(0.1, Vec3::ZERO);
        }
        let _ = renderer.set_exposure(0.70);
        renderer.set_ibl_intensity(0.32);
        renderer.set_light(Light {
            direction: [-0.55, 0.34, 0.65],
            color: [0.68, 0.80, 1.0],
            intensity: 1.65,
        });
        renderer.set_volumetric_clouds(VolumetricCloudsConfig {
            coverage: 0.90,
            density: 1.65,
            altitude_m: 850.0,
            time_s: 36.0,
            wind_xz: [18.0, 8.0],
            silver_lining: 0.45,
            steps: 24,
        });
        renderer.set_atmosphere(0.032, 0.14, [0.16, 0.22, 0.32], 0.25, 0.30);
        renderer.set_weather_params(4.0, 0.92, 0.62, 1.5);
        let rain_gpu: Vec<ParticleGpu> = storm
            .generate_precipitation_particles(Vec3::new(0.0, 1.6, 0.0), 520)
            .into_iter()
            .map(|(pos, col, size)| ParticleGpu {
                pos_size: [pos[0], pos[1], pos[2], size.clamp(0.015, 0.032)],
                color_alpha: [col[0] * 0.9, col[1] * 0.95, col[2], col[3] * 0.85],
            })
            .collect();
        renderer.set_particles(&rain_gpu);
        for _ in 0..16 {
            renderer.frame();
        }
        let rgba = pollster::block_on(renderer.capture_rgba())?;
        let p = dir.join("02_dynamic_weather_storm.png");
        save_rgba_png(&p, 1920, 1080, &rgba)?;
        exported_pngs.push(p.display().to_string());
        renderer.set_particles(&[]);
    }

    // Export Showcase 03: True Per-Object Motion Blur (stationary camera, fast-moving spheres vs sharp static sphere)
    if let Some(dir) = export_dir {
        renderer.set_micromesh_enabled(false);
        let _ = renderer.set_exposure(0.85);
        renderer.set_ibl_intensity(0.68);
        renderer.set_light(Light {
            direction: [0.65, 0.55, 0.52],
            color: [1.0, 0.94, 0.84],
            intensity: 2.5,
        });
        renderer.set_weather_params(0.0, 0.0, 0.0, 0.0);
        renderer.set_atmosphere(0.005, 0.10, [0.54, 0.66, 0.84], 0.15, 0.25);
        renderer.set_volumetric_clouds(VolumetricCloudsConfig {
            coverage: 0.45,
            density: 0.92,
            altitude_m: 1400.0,
            time_s: 8.0,
            wind_xz: [8.0, 3.0],
            silver_lining: 1.0,
            steps: 18,
        });
        renderer.set_local_fog_volumes(&[]);
        renderer.set_decals(&[]);
        renderer.set_cinematic_post(CinematicPostConfig {
            dof_focus_distance: 7.6,
            dof_aperture: 0.0,
            motion_blur_strength: 1.0,
            motion_blur_max_px: 48.0,
            ..Default::default()
        });
        let mb_f1 = [
            TemporalInstance { id: 100, mesh: MeshInstance::dielectric([ 0.0,  0.0,  0.0], 1.0, [0.20, 0.20, 0.22], 0.38) },
            TemporalInstance { id: 1,   mesh: MeshInstance::dielectric([-3.9,  0.74, 0.0], 1.0, [0.85, 0.10, 0.08], 0.26) },
            TemporalInstance { id: 2,   mesh: MeshInstance::metal_cube([-1.4,  0.74, 0.0], 1.0, [0.92, 0.70, 0.18]) },
            TemporalInstance { id: 3,   mesh: MeshInstance::dielectric([ 2.8,  0.74, 0.0], 1.0, [0.10, 0.36, 0.88], 0.28) },
            TemporalInstance { id: 4,   mesh: MeshInstance::dielectric([ 0.0, -5.0,  0.0], 0.1, [0.0; 3], 0.5) },
            TemporalInstance { id: 5,   mesh: MeshInstance::dielectric([ 0.0, -5.0,  0.0], 0.1, [0.0; 3], 0.5) },
            TemporalInstance { id: 6,   mesh: MeshInstance::dielectric([ 0.0, -5.0,  0.0], 0.1, [0.0; 3], 0.5) },
            TemporalInstance { id: 7,   mesh: MeshInstance::dielectric([ 0.0, -5.0,  0.0], 0.1, [0.0; 3], 0.5) },
        ];
        let mb_f2 = [
            TemporalInstance { id: 100, mesh: MeshInstance::dielectric([ 0.0,  0.0,  0.0], 1.0, [0.20, 0.20, 0.22], 0.38) },
            // Left crimson & center gold zoom +0.95m horizontally while camera and right cobalt sphere stay locked!
            TemporalInstance { id: 1,   mesh: MeshInstance::dielectric([-2.95, 0.74, 0.0], 1.0, [0.85, 0.10, 0.08], 0.26) },
            TemporalInstance { id: 2,   mesh: MeshInstance::metal_cube([-0.45, 0.74, 0.0], 1.0, [0.92, 0.70, 0.18]) },
            TemporalInstance { id: 3,   mesh: MeshInstance::dielectric([ 2.8,  0.74, 0.0], 1.0, [0.10, 0.36, 0.88], 0.28) },
            TemporalInstance { id: 4,   mesh: MeshInstance::dielectric([ 0.0, -5.0,  0.0], 0.1, [0.0; 3], 0.5) },
            TemporalInstance { id: 5,   mesh: MeshInstance::dielectric([ 0.0, -5.0,  0.0], 0.1, [0.0; 3], 0.5) },
            TemporalInstance { id: 6,   mesh: MeshInstance::dielectric([ 0.0, -5.0,  0.0], 0.1, [0.0; 3], 0.5) },
            TemporalInstance { id: 7,   mesh: MeshInstance::dielectric([ 0.0, -5.0,  0.0], 0.1, [0.0; 3], 0.5) },
        ];
        renderer.reset_temporal_history();
        renderer.set_temporal_scene(cam_show, &mb_f1)?;
        for _ in 0..8 {
            renderer.frame();
        }
        renderer.set_temporal_scene(cam_show, &mb_f2)?;
        renderer.frame();
        let rgba = pollster::block_on(renderer.capture_rgba())?;
        let p = dir.join("03_per_object_motion_blur.png");
        save_rgba_png(&p, 1920, 1080, &rgba)?;
        exported_pngs.push(p.display().to_string());
    }

    // Restore full showcase settings & measure exact hardware GPU timestamp frame times (30 frames, MicroMesh ON!)
    renderer.set_micromesh_enabled(true);
    renderer.set_weather_params(2.5, 0.55, 0.15, 0.8);
    renderer.set_cinematic_post(CinematicPostConfig {
        dof_focus_distance: 6.5,
        dof_aperture: 3.2,
        motion_blur_strength: 0.45,
        motion_blur_max_px: 14.0,
        ..Default::default()
    });
    renderer.set_local_fog_volumes(&[
        LocalFogVolume { center: [-3.4, 0.9, -2.6], radius: 2.6, color: [0.76, 0.84, 0.96], density: 0.22 },
        LocalFogVolume { center: [ 3.2, 0.9, -2.6], radius: 2.4, color: [0.98, 0.78, 0.56], density: 0.20 },
    ]);
    renderer.set_decals(&[ProjectedDecal {
        center: [0.0, 0.0, 1.55],
        radius: 0.95,
        normal: [0.0, 1.0, 0.0],
        opacity: 0.90,
        color: [1.0, 0.36, 0.08],
        emissive: 1.15,
    }]);
    renderer.reset_temporal_history();
    renderer.set_temporal_scene(cam_show, &showcase_insts)?;
    for _ in 0..8 {
        renderer.frame();
    }
    let samples = renderer.profile_gpu_frames(30, |i, cam, _| {
        let cut_yaw = if i % 10 == 0 {
            std::f32::consts::FRAC_PI_4
        } else {
            i as f32 * 0.015
        };
        cam.eye = [cut_yaw.sin() * 6.9, 1.95, cut_yaw.cos() * 6.9];
        Ok(())
    })?;
    let mut show_ms: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
    show_ms.sort_by(f64::total_cmp);
    let show_p50 = show_ms[show_ms.len() / 2];

    // =========================================================================
    // 3B. Integrated 1,024-Light ReSTIR DI/GI + HW RT Shadows inside `Renderer` @ 1080p
    // =========================================================================
    let pillar = make_box_mesh(0.45, 1.8, 0.45);
    let hall_meshes = vec![
        make_floor_mesh(18.0, 0.0),
        pillar.clone(),
        pillar.clone(),
        pillar.clone(),
        pillar.clone(),
        smooth_sphere.clone(),
        smooth_sphere.clone(),
    ];
    renderer.set_micromesh_enabled(false);
    renderer.set_indexed_materials(&hall_meshes, &vec![None; hall_meshes.len()])?;
    renderer.set_light(Light { direction: [0.0, 1.0, 0.0], color: [0.15, 0.20, 0.35], intensity: 0.08 });
    renderer.set_ibl_intensity(0.05);
    renderer.set_ray_traced_skylight_samples(0)?;
    renderer.set_ray_traced_reflections(0)?;
    renderer.set_ray_traced_gi(false)?;
    renderer.set_volumetric_clouds(VolumetricCloudsConfig::default());
    renderer.set_local_fog_volumes(&[]);
    renderer.set_decals(&[]);
    renderer.set_atmosphere(0.0, 0.1, [0.05, 0.06, 0.09], 0.38, 0.0);
    renderer.set_cinematic_post(CinematicPostConfig::default());
    renderer.set_weather_params(0.0, 0.18, 0.0, 0.0);

    let hall_insts = [
        TemporalInstance { id: 200, mesh: MeshInstance::dielectric([ 0.0, 0.0,  0.0], 1.0, [0.68, 0.66, 0.64], 0.35) },
        TemporalInstance { id: 201, mesh: MeshInstance::dielectric([-3.2, 1.8, -2.0], 1.0, [0.78, 0.75, 0.72], 0.45) },
        TemporalInstance { id: 202, mesh: MeshInstance::dielectric([ 3.2, 1.8, -2.0], 1.0, [0.78, 0.75, 0.72], 0.45) },
        TemporalInstance { id: 203, mesh: MeshInstance::dielectric([-3.2, 1.8,  2.2], 1.0, [0.78, 0.75, 0.72], 0.45) },
        TemporalInstance { id: 204, mesh: MeshInstance::dielectric([ 3.2, 1.8,  2.2], 1.0, [0.78, 0.75, 0.72], 0.45) },
        TemporalInstance { id: 205, mesh: MeshInstance::metal_cube([-1.1, 0.75, 0.4], 1.0, [0.85, 0.85, 0.88]) },
        TemporalInstance { id: 206, mesh: MeshInstance::dielectric([ 1.1, 0.75, 0.4], 1.0, [0.82, 0.80, 0.76], 0.25) },
    ];
    // 1,024 dynamic lights organized into coherent warm-amber, sapphire-cyan, magenta, and emerald
    // architectural zones casting real HW RT shadows around the 4 pillars and 2 hero spheres!
    let mut hall_lights = Vec::with_capacity(1024);
    for i in 0..1024u32 {
        let gx = (i % 32) as f32 / 31.0 - 0.5;
        let gz = (i / 32) as f32 / 31.0 - 0.5;
        let wx = gx * 14.0;
        let wz = gz * 14.0;
        let (r, g, b) = if wx < -2.2 {
            (1.0, 0.45, 0.12) // warm golden-amber left colonnade
        } else if wx > 2.2 {
            (0.14, 0.72, 1.0) // cool sapphire-cyan right colonnade
        } else if wz < -1.0 {
            (0.96, 0.22, 0.62) // deep rose-magenta rear sanctuary
        } else {
            (0.24, 0.92, 0.55) // emerald lantern center court
        };
        hall_lights.push(DynamicLightGpu {
            position_radius: [wx, 1.45 + (i % 4) as f32 * 0.35, wz, 4.4],
            color_intensity: [r, g, b, 0.16],
            normal_area: [0.0; 4],
        });
    }
    let cam_hall = Camera {
        eye: [0.0, 4.8, 9.2],
        target: [0.0, 0.8, -1.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 50.0,
        znear: 0.1,
        zfar: 150.0,
    };
    let _ = renderer.set_exposure(1.0);
    renderer.set_rt_denoise(0.65);
    renderer.set_dynamic_lights(&hall_lights);
    renderer.set_restir_candidates(24);
    renderer.set_temporal_scene(cam_hall, &hall_insts)?;
    for _ in 0..24 {
        renderer.frame();
    }
    if let Some(dir) = export_dir {
        let rgba = pollster::block_on(renderer.capture_rgba())?;
        let p = dir.join("05_restir_1024_lights_gi.png");
        save_rgba_png(&p, 1920, 1080, &rgba)?;
        exported_pngs.push(p.display().to_string());
    }
    let restir_int_samples = renderer.profile_gpu_frames(24, |_, _, _| Ok(()))?;
    let mut restir_int_ms: Vec<f64> = restir_int_samples.iter().map(|s| s.total_ms).collect();
    restir_int_ms.sort_by(f64::total_cmp);
    let restir_int_p50 = restir_int_ms[restir_int_ms.len() / 2];

    // =========================================================================
    // 4. Cross-Platform 12-Target Budget + Adaptive Governor Stress Test
    // =========================================================================
    let mut platform_checks = Vec::new();
    for &target in PlatformTarget::ALL {
        let p = renderer.apply_platform_profile(target);
        let mut gov = FrameBudgetGovernor::new(target);
        let (adj_scale, adj_err, adj_steps) = gov.observe(show_p50 as f32);
        platform_checks.push(json!({
            "platform": p.display_name,
            "api": p.graphics_api,
            "target_fps": p.target_fps,
            "budget_ms": p.frame_budget_ms(),
            "observed_ms": show_p50,
            "measured_on_target_hardware": false,
            "simulated": true,
            "desktop_gpu_time_within_declared_budget": show_p50 <= p.frame_budget_ms() as f64,
            "governor_scale": adj_scale,
            "governor_meshlet_error": adj_err,
            "governor_cloud_steps": adj_steps
        }));
    }

    Ok(json!({
        "backend": label,
        "adapter": info.name,
        "exported_showcase_pngs": exported_pngs,
        "micromesh_nanite_class": {
            "dag_build_ms": dag_build_ms,
            "dag_lod_levels": dag.lod_levels,
            "lod0_meshlets_per_asset": dag.lod0_meshlets,
            "resolutions": meshlet_res,
            "zoom_sweep_triangles_50m_to_10m": zoom_tris
        },
        "restir_di_gi_radiance_cache": {
            "standalone_720p": {
                "resolution": "1280x720",
                "dynamic_lights": 1024,
                "candidates_per_px": 16,
                "radiance_cache_cells": aether_render::RADIANCE_CACHE_CELLS,
                "frame_ms": restir_ms,
                "fps": 1000.0 / restir_ms.max(1e-4)
            },
            "integrated_renderer_1080p_hw_rt": {
                "resolution": "1920x1080",
                "dynamic_lights": 1024,
                "hw_rt_visibility_rays": true,
                "p50_gpu_ms": restir_int_p50,
                "fps": 1000.0 / restir_int_p50.max(1e-4)
            }
        },
        "full_aaaa_photoreal_showcase_1080p": {
            "integrated_micromesh_stats": integrated_mm_stats.map(|s| json!({
                "visible_meshlets": s.visible_meshlets,
                "visible_triangles": s.visible_triangles,
                "lod_culled": s.lod_culled,
                "cone_culled": s.cone_culled,
                "occlusion_culled_hiz": s.occlusion_culled
            })),
            "features": [
                "Unified Integrated MicroMesh + Hi-Z Occlusion Culling",
                "Boundary-Locked QEM Cluster LOD DAG",
                "SSS (Skin/Wax/Foliage)",
                "Marschner Strand Hair",
                "Animated Water + Beer-Lambert + Chromatic Caustics",
                "Clearcoat Car Paint",
                "2-Bounce HW RT GI + Reflections",
                "Ray-Marched Volumetric Clouds",
                "Local 3D Fog Volumes",
                "Projected Emissive Decals",
                "Physical Bokeh DoF",
                "True Per-Object + Camera Motion Blur",
                "Rain Wetness + Snow Accumulation"
            ],
            "p50_gpu_ms": show_p50,
            "fps": 1000.0 / show_p50.max(1e-4)
        },
        "cross_platform_profiles_checked_on_desktop_gpu": platform_checks.len(),
        "cross_platform_note": "SIMULATED: one desktop-GPU timing compared with each platform's declared frame budget and run through the governor. Nothing here was measured on those platforms' hardware.",
        "platforms": platform_checks
    }))
}

fn bench_cpu_motion_and_weather() -> serde_json::Value {
    let mut weather = WeatherSystem::from_preset(WeatherPreset::Thunderstorm);
    let mut db = MotionDatabase::default();
    for i in 0..512usize {
        let f = i as f32 * 0.05;
        db.push(MotionFeature {
            clip_id: i % 8,
            frame_time: (i % 64) as f32 * 0.033,
            future_pos_xz: [[f.sin(), f.cos()], [f.sin() * 2.0, f.cos() * 2.0], [f.sin() * 3.0, f.cos() * 3.0]],
            future_dir_xz: [[f.sin(), f.cos()]; 3],
            left_foot_pos: [-0.15, 0.0, 0.2 * f.sin()],
            right_foot_pos: [0.15, 0.0, -0.2 * f.sin()],
            hip_velocity: [f.sin() * 4.0, 0.0, f.cos() * 4.0],
        });
    }
    let query = db.entries[123];
    let mut inert = Inertializer::new(24, 0.12);
    let rest = vec![
        JointPose {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        24
    ];
    let cut = vec![
        JointPose {
            translation: Vec3::new(0.2, 0.1, -0.1),
            rotation: Quat::from_rotation_y(0.8),
            scale: Vec3::ONE,
        };
        24
    ];
    inert.trigger_transition(&rest, &rest, &cut, 1.0 / 60.0);

    let mut strands: Vec<VerletChain> = (0..100)
        .map(|i| VerletChain::new(Vec3::new(i as f32 * 0.5, 2.0, 0.0), 8, 0.12, Vec3::NEG_Y))
        .collect();
    let mut cloths: Vec<ClothGrid> = (0..10)
        .map(|i| ClothGrid::new(Vec3::new(i as f32 * 3.0, 3.0, 0.0), 8, 8, 0.2))
        .collect();

    let steps = 60u32;
    let t0 = Instant::now();
    let mut matched_clip = 0usize;
    let mut precip_count = 0usize;
    for s in 0..steps {
        let dt = 1.0 / 60.0;
        let _solar = weather.step(dt, Vec3::ZERO);
        let precip = weather.generate_precipitation_particles(Vec3::new(0.0, 2.0, 0.0), 1024);
        precip_count = precip.len();
        for (c, strand) in strands.iter_mut().enumerate().take(100) {
            let root = Vec3::new(c as f32 * 0.5, 1.8, 0.0);
            let _ik = solve_two_bone_ik(root, 0.9, 0.9, root + Vec3::new(0.2, -1.4, 0.3), root + Vec3::Z);
            let mut chain = [root, root + Vec3::Y * 0.4, root + Vec3::Y * 0.8, root + Vec3::Y * 1.2];
            let _err = solve_fabrik(&mut chain, root + Vec3::new(0.5, 0.9, 0.4), 6, 1e-3);
            if let Some(m) = db.search(&query, 1.0, 0.5, Some((matched_clip, s as f32 * dt)), 0.05) {
                matched_clip = m.clip_id;
            }
            strand.step(root, dt, Vec3::new(0.0, -9.81, 0.0), &weather.wind, weather.time_s, &[], 3);
        }
        let _pose = inert.apply(&cut, dt);
        for cloth in &mut cloths {
            cloth.step(dt, Vec3::new(0.0, -9.81, 0.0), &weather.wind, weather.time_s, 3);
        }
    }
    let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let per_frame_ms = total_ms / f64::from(steps);

    json!({
        "characters_simulated": 100,
        "motion_db_poses": 512,
        "verlet_hair_strands": 100,
        "cloth_grids_8x8": 10,
        "precipitation_particles": precip_count,
        "surface_wetness": weather.surface_wetness,
        "inertializer_residual": inert.max_position_residual(),
        "matched_clip": matched_clip,
        "cpu_ms_per_frame": per_frame_ms,
        "sim_hz_capacity": 1000.0 / per_frame_ms.max(1e-4)
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let showcase_dir = std::env::var_os("AETHER_EVIDENCE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/evidence"))
        .join("aaaa-showcase");
    let contention = aether_core::bench_support::sample_gpu_contention();
    eprintln!("GPU contention guard: {}", contention.note);
    let dx12 = bench_backend(wgpu::Backends::DX12, "Dx12", Some(&showcase_dir))?;
    let vulkan = bench_backend(wgpu::Backends::VULKAN, "Vulkan", None)?;
    let cpu = bench_cpu_motion_and_weather();
    let report = json!({
        "suite": "aether_aaaa_photoreal_stress_benchmark",
        "contention": contention.to_json(),
        "contended": contention.contended,
        "dx12": dx12,
        "vulkan": vulkan,
        "cpu_motion_animation_weather": cpu
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
