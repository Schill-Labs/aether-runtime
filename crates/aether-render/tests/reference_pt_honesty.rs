//! Automated GPU honesty & radiometry tests for `OfflineReferencePathTracer`.
//!
//! Law 4 (`docs/MASTER_PLAN.md`): These tests MUST run and fail loudly on any machine
//! with a hardware ray-query GPU (e.g. RTX 5060 Ti). They print `SKIPPED: <reason>`
//! ONLY on machines lacking a hardware ray-query GPU adapter (and panic even then if
//! `AETHER_REQUIRE_GPU=1` is set).

use aether_render::{
    open_rt_device_for_reference, render_reference_scene_on_device, Camera, ClearColor,
    HdrEnvironment, Light, PathTracerConfig, ReferenceBackground, ReferenceEnv, ReferenceMaterial,
    ReferencePtConfig, ReferencePtOutput, ReferencePtScene, RenderEntityDesc, RenderMaterialDesc,
    RenderMaterialHandle, RenderMeshAsset, RenderMeshHandle, RenderSceneSnapshot, Renderer,
    ToneMap, Vertex,
};
use glam::{Mat4, Vec3};
use std::f32::consts::PI;

fn require_rt_gpu() -> Option<(wgpu::Device, wgpu::Queue, wgpu::AdapterInfo, wgpu::Backends)> {
    for backend in [wgpu::Backends::VULKAN, wgpu::Backends::DX12] {
        if let Ok((device, queue, info)) = open_rt_device_for_reference(backend) {
            return Some((device, queue, info, backend));
        }
    }
    if std::env::var("AETHER_REQUIRE_GPU").is_ok() {
        panic!("AETHER_REQUIRE_GPU is set, but no hardware ray-query GPU adapter was found");
    }
    println!("SKIPPED: no hardware ray-query GPU adapter available");
    None
}

fn build_uv_sphere(radius: f32, stacks: u32, slices: u32) -> (Vec<Vertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for i in 0..=stacks {
        let v = i as f32 / stacks as f32;
        let phi = v * PI;
        let sin_p = phi.sin();
        let cos_p = phi.cos();
        for j in 0..=slices {
            let u = j as f32 / slices as f32;
            let theta = u * 2.0 * PI;
            let nx = sin_p * theta.cos();
            let ny = cos_p;
            let nz = sin_p * theta.sin();
            vertices.push(Vertex {
                position: [nx * radius, ny * radius, nz * radius],
                normal: [nx, ny, nz],
            });
        }
    }
    let stride = slices + 1;
    for i in 0..stacks {
        for j in 0..slices {
            let a = i * stride + j;
            let b = a + stride;
            let c = a + 1;
            let d = b + 1;
            if i != 0 {
                indices.extend_from_slice(&[a, c, b]);
            }
            if i != stacks - 1 {
                indices.extend_from_slice(&[c, d, b]);
            }
        }
    }
    (vertices, indices)
}

fn build_furnace_scene(mat: ReferenceMaterial) -> ReferencePtScene {
    let camera = Camera {
        eye: [0.0, 0.0, 3.0],
        target: [0.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 45.0,
        znear: 0.05,
        zfar: 100.0,
    };
    let mut scene = ReferencePtScene::new(
        camera,
        ReferenceEnv::Uniform([1.0, 1.0, 1.0]),
        ReferenceBackground::Environment,
    );
    scene.materials.push(mat);
    let (verts, idxs) = build_uv_sphere(1.0, 48, 64);
    scene.push_mesh(&verts, &idxs, &[], &[], Mat4::IDENTITY, 0);
    scene
}

struct FurnaceReport {
    mean_rgb: [f64; 3],
    center_rgb: [f64; 3],
    limb_rgb: [f64; 3],
    std_luma: f64,
}

fn analyze_furnace_sphere(width: u32, height: u32, pixels: &[[f32; 4]]) -> FurnaceReport {
    // Camera at z=3, fov=45deg, sphere radius=1 -> projected angular radius sin(theta)=1/3,
    // screen radius in NDC = tan(asin(1/3)) / tan(22.5deg) = (1/sqrt(8)) / tan(22.5deg) ~= 0.85355
    let r_ndc = (1.0_f64 / 8.0_f64.sqrt()) / (22.5_f64.to_radians().tan());
    let mut all_sum = [0.0_f64; 3];
    let mut all_n = 0usize;
    let mut center_sum = [0.0_f64; 3];
    let mut center_n = 0usize;
    let mut limb_sum = [0.0_f64; 3];
    let mut limb_n = 0usize;
    let mut lumas = Vec::new();

    for y in 0..height {
        let ny = 1.0 - 2.0 * (y as f64 + 0.5) / height as f64;
        for x in 0..width {
            let nx = 2.0 * (x as f64 + 0.5) / width as f64 - 1.0;
            let r_norm = (nx * nx + ny * ny).sqrt() / r_ndc;
            if r_norm < 0.94 {
                let p = pixels[(y * width + x) as usize];
                for c in 0..3 {
                    all_sum[c] += p[c] as f64;
                }
                all_n += 1;
                lumas.push(0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64);
                if r_norm < 0.50 {
                    for c in 0..3 {
                        center_sum[c] += p[c] as f64;
                    }
                    center_n += 1;
                } else if (0.72..0.90).contains(&r_norm) {
                    for c in 0..3 {
                        limb_sum[c] += p[c] as f64;
                    }
                    limb_n += 1;
                }
            }
        }
    }
    let mean_rgb = all_sum.map(|s| s / all_n.max(1) as f64);
    let center_rgb = center_sum.map(|s| s / center_n.max(1) as f64);
    let limb_rgb = limb_sum.map(|s| s / limb_n.max(1) as f64);
    let mean_l = lumas.iter().sum::<f64>() / lumas.len().max(1) as f64;
    let var_l = lumas
        .iter()
        .map(|&l| (l - mean_l) * (l - mean_l))
        .sum::<f64>()
        / lumas.len().max(1) as f64;
    FurnaceReport {
        mean_rgb,
        center_rgb,
        limb_rgb,
        std_luma: var_l.sqrt(),
    }
}

fn validate_furnace_output(
    width: u32,
    height: u32,
    pixels: &[[f32; 4]],
    max_rel_err: f64,
    max_std: f64,
) -> Result<FurnaceReport, String> {
    let r = analyze_furnace_sphere(width, height, pixels);
    for (name, rgb) in [
        ("overall", r.mean_rgb),
        ("center", r.center_rgb),
        ("limb", r.limb_rgb),
    ] {
        for (c, &val) in rgb.iter().enumerate() {
            if !val.is_finite() || (val - 1.0).abs() > max_rel_err {
                return Err(format!(
                    "furnace {name} channel {c} = {val:.5} (expected 1.0 +/- {max_rel_err:.4})"
                ));
            }
        }
    }
    if r.std_luma > max_std {
        return Err(format!(
            "furnace luma std = {:.5} exceeds limit {:.4}",
            r.std_luma, max_std
        ));
    }
    Ok(r)
}

#[test]
fn furnace_validator_fails_on_biased_radiance() {
    let w = 64;
    let h = 64;
    let exact = vec![[1.0_f32, 1.0, 1.0, 1.0]; (w * h) as usize];
    assert!(validate_furnace_output(w, h, &exact, 0.01, 0.03).is_ok());

    let dark = vec![[0.97_f32, 0.97, 0.97, 1.0]; (w * h) as usize];
    assert!(
        validate_furnace_output(w, h, &dark, 0.01, 0.03).is_err(),
        "validator must reject 3% energy loss"
    );

    let bright = vec![[1.03_f32, 1.03, 1.03, 1.0]; (w * h) as usize];
    assert!(
        validate_furnace_output(w, h, &bright, 0.01, 0.03).is_err(),
        "validator must reject 3% energy gain"
    );
}

#[test]
fn existing_restir_pt_audit_fails_honest_reference_criteria() {
    let Some((_dev, _q, info, backend)) = require_rt_gpu() else {
        return;
    };
    println!(
        "Auditing existing PathTracerConfig (ReSTIR-PT) on {} ({:?})",
        info.name, backend
    );

    let instance = wgpu::Instance::new(aether_render::preferred_instance_descriptor(backend));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .expect("request adapter");
    let mut renderer = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
        128, 128, &adapter, true,
    ))
    .expect("open renderer");
    assert!(
        renderer.has_hardware_ray_tracing(),
        "expected hardware RT on {}",
        info.name
    );

    // Uniform white HDR panorama [1, 1, 1]
    let white_pano = vec![[1.0_f32; 3]; 64 * 32];
    renderer
        .set_hdr_environment(Some(HdrEnvironment {
            width: 64,
            height: 32,
            rgb: &white_pano,
        }))
        .expect("set white pano");
    renderer.set_ibl_intensity(1.0);
    renderer.set_light(Light {
        intensity: 0.0,
        ..Light::default()
    });
    renderer.set_clear(ClearColor {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    });
    renderer.set_tone_map(ToneMap::Reinhard);
    renderer.set_exposure(1.0).unwrap();
    renderer.set_temporal_aa(false).unwrap();

    let (verts, idxs) = build_uv_sphere(1.0, 32, 48);
    let snapshot = RenderSceneSnapshot {
        camera: Some(
            Camera {
                eye: [0.0, 0.0, 3.0],
                target: [0.0, 0.0, 0.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 45.0,
                znear: 0.05,
                zfar: 100.0,
            }
            .into(),
        ),
        meshes: vec![RenderMeshAsset {
            handle: RenderMeshHandle(1),
            vertices: verts,
            indices: idxs,
            texcoords: Vec::new(),
            tangents: Vec::new(),
            emission: [0.0; 3],
            generation: 1,
        }],
        textures: Vec::new(),
        materials: vec![RenderMaterialDesc {
            handle: RenderMaterialHandle(1),
            base_color_factor: [1.0, 1.0, 1.0, 1.0],
            metallic: 0.0,
            roughness: 1.0,
            ..Default::default()
        }],
        entities: vec![RenderEntityDesc {
            id: 1,
            mesh: RenderMeshHandle(1),
            material: RenderMaterialHandle(1),
            ..Default::default()
        }],
        ..Default::default()
    };
    renderer
        .try_sync_scene_snapshot(&snapshot)
        .expect("sync furnace snapshot");

    // Disable denoiser/spatial reuse to test the raw existing path_tracer.rs math
    renderer.set_path_tracer_config(PathTracerConfig {
        enabled: true,
        max_bounces: 4,
        samples_per_frame: 4,
        firefly_clamp: 14.0,
        sky_bounce_boost: 1.0,
        realtime_denoised: false,
        restir_spatial_reuse: false,
        svgf_iterations: 0,
        temporal_blend_min: 0.08,
    });
    for _ in 0..32 {
        let _ = renderer.frame_stats();
    }
    let hdr_bytes = pollster::block_on(renderer.capture_hdr_rgba16f()).expect("capture hdr");
    let pixels: Vec<[f32; 4]> = hdr_bytes
        .chunks_exact(8)
        .map(|c| {
            [
                half::f16::from_le_bytes([c[0], c[1]]).to_f32(),
                half::f16::from_le_bytes([c[2], c[3]]).to_f32(),
                half::f16::from_le_bytes([c[4], c[5]]).to_f32(),
                half::f16::from_le_bytes([c[6], c[7]]).to_f32(),
            ]
        })
        .collect();
    let audit = validate_furnace_output(128, 128, &pixels, 0.01, 0.05);
    println!("Existing PathTracerConfig white-furnace audit result: {:?}", audit.as_ref().err());
    assert!(
        audit.is_err(),
        "audit expected existing PathTracerConfig (ReSTIR-PT) to fail the 1% white-furnace test"
    );
}

#[test]
fn white_furnace_diffuse_sphere_uniform_within_1_percent() {
    let Some((device, queue, info, _)) = require_rt_gpu() else {
        return;
    };
    let cfg = ReferencePtConfig {
        width: 128,
        height: 128,
        spp: 512,
        samples_per_batch: 16,
        max_bounces: 8,
        seed: 42,
        tone_map: ToneMap::AcesFilmic,
        exposure: 1.0,
    };

    // 1. Standard PBR diffuse white dielectric (albedo=1, metallic=0, roughness=1, ior=1.5)
    let scene_pbr = build_furnace_scene(ReferenceMaterial {
        base_color: [1.0, 1.0, 1.0],
        metallic: 0.0,
        roughness: 1.0,
        ior: 1.5,
        ..Default::default()
    });
    let out_pbr = render_reference_scene_on_device(&device, &queue, &info, &scene_pbr, &cfg)
        .expect("render pbr white furnace");
    let rep_pbr = validate_furnace_output(cfg.width, cfg.height, &out_pbr.linear_rgba32f, 0.01, 0.03)
        .expect("PBR diffuse white sphere must pass white furnace within 1%");
    println!(
        "White furnace (PBR dielectric r=1.0): mean={:?} center={:?} limb={:?} std={:.5} ({:.1} ms)",
        rep_pbr.mean_rgb, rep_pbr.center_rgb, rep_pbr.limb_rgb, rep_pbr.std_luma, out_pbr.stats.render_ms
    );

    // 2. Pure Lambertian white sphere (ior=1.0)
    let scene_lamb = build_furnace_scene(ReferenceMaterial::pure_lambertian([1.0, 1.0, 1.0]));
    let out_lamb = render_reference_scene_on_device(&device, &queue, &info, &scene_lamb, &cfg)
        .expect("render lambertian white furnace");
    let rep_lamb =
        validate_furnace_output(cfg.width, cfg.height, &out_lamb.linear_rgba32f, 0.01, 0.03)
            .expect("Pure Lambertian white sphere must pass white furnace within 1%");
    println!(
        "White furnace (Pure Lambertian): mean={:?} center={:?} limb={:?} std={:.5}",
        rep_lamb.mean_rgb, rep_lamb.center_rgb, rep_lamb.limb_rgb, rep_lamb.std_luma
    );
}

#[test]
fn energy_conservation_rough_metals_and_dielectrics() {
    let Some((device, queue, info, _)) = require_rt_gpu() else {
        return;
    };
    let cfg = ReferencePtConfig {
        width: 96,
        height: 96,
        spp: 384,
        samples_per_batch: 16,
        max_bounces: 8,
        seed: 7,
        tone_map: ToneMap::AcesFilmic,
        exposure: 1.0,
    };

    for &roughness in &[0.05_f32, 0.25, 0.50, 0.75, 1.0] {
        // White rough metal
        let metal_scene = build_furnace_scene(ReferenceMaterial {
            base_color: [1.0, 1.0, 1.0],
            metallic: 1.0,
            roughness,
            ior: 1.5,
            ..Default::default()
        });
        let out_m = render_reference_scene_on_device(&device, &queue, &info, &metal_scene, &cfg)
            .expect("render white metal furnace");
        let rep_m = analyze_furnace_sphere(cfg.width, cfg.height, &out_m.linear_rgba32f);
        println!(
            "White metal r={roughness:.2}: mean={:.4} center={:.4} limb={:.4}",
            rep_m.mean_rgb[0], rep_m.center_rgb[0], rep_m.limb_rgb[0]
        );
        for c in 0..3 {
            assert!(
                (rep_m.mean_rgb[c] - 1.0).abs() <= 0.015,
                "white metal r={roughness} ch={c} mean={:.5} violated 1.5% energy conservation",
                rep_m.mean_rgb[c]
            );
        }

        // White rough dielectric
        let diel_scene = build_furnace_scene(ReferenceMaterial {
            base_color: [1.0, 1.0, 1.0],
            metallic: 0.0,
            roughness,
            ior: 1.5,
            ..Default::default()
        });
        let out_d = render_reference_scene_on_device(&device, &queue, &info, &diel_scene, &cfg)
            .expect("render white dielectric furnace");
        let rep_d = analyze_furnace_sphere(cfg.width, cfg.height, &out_d.linear_rgba32f);
        println!(
            "White dielectric r={roughness:.2}: mean={:.4} center={:.4} limb={:.4}",
            rep_d.mean_rgb[0], rep_d.center_rgb[0], rep_d.limb_rgb[0]
        );
        for c in 0..3 {
            assert!(
                (rep_d.mean_rgb[c] - 1.0).abs() <= 0.015,
                "white dielectric r={roughness} ch={c} mean={:.5} violated 1.5% energy conservation",
                rep_d.mean_rgb[c]
            );
        }
    }

    // Colored rough metal (Gold)
    let gold_scene = build_furnace_scene(ReferenceMaterial {
        base_color: [1.0, 0.78, 0.34],
        metallic: 1.0,
        roughness: 0.5,
        ior: 1.5,
        ..Default::default()
    });
    let out_g = render_reference_scene_on_device(&device, &queue, &info, &gold_scene, &cfg)
        .expect("render gold metal");
    let rep_g = analyze_furnace_sphere(cfg.width, cfg.height, &out_g.linear_rgba32f);
    println!("Gold metal r=0.50: mean={:?}", rep_g.mean_rgb);
    assert!(rep_g.mean_rgb[0] <= 1.015 && rep_g.mean_rgb[0] >= 0.97);
    assert!(rep_g.mean_rgb[0] > rep_g.mean_rgb[1] && rep_g.mean_rgb[1] > rep_g.mean_rgb[2]);
    assert!(rep_g.mean_rgb[2] >= 0.28 && rep_g.mean_rgb[2] <= 0.55);

    // Colored rough dielectric (Mid-gray 0.5)
    let gray_scene = build_furnace_scene(ReferenceMaterial {
        base_color: [0.5, 0.5, 0.5],
        metallic: 0.0,
        roughness: 0.5,
        ior: 1.5,
        ..Default::default()
    });
    let out_gr = render_reference_scene_on_device(&device, &queue, &info, &gray_scene, &cfg)
        .expect("render gray dielectric");
    let rep_gr = analyze_furnace_sphere(cfg.width, cfg.height, &out_gr.linear_rgba32f);
    println!("Gray dielectric r=0.50: mean={:?}", rep_gr.mean_rgb);
    for c in 0..3 {
        assert!(
            (0.49..=0.58).contains(&rep_gr.mean_rgb[c]),
            "gray dielectric ch={c} = {:.4} out of physical bounds",
            rep_gr.mean_rgb[c]
        );
    }
}

// ============================================================================
// Classic Cornell University Program of Computer Graphics Cornell Box
// ============================================================================

struct CpuTri {
    p0: [f64; 3],
    p1: [f64; 3],
    p2: [f64; 3],
    n: [f64; 3],
    albedo: [f64; 3],
    emissive: [f64; 3],
}

fn push_quad(
    scene: &mut ReferencePtScene,
    cpu_tris: &mut Vec<CpuTri>,
    pts: [[f32; 3]; 4],
    mat_idx: u32,
) {
    let p0 = Vec3::from_array(pts[0]);
    let p1 = Vec3::from_array(pts[1]);
    let p2 = Vec3::from_array(pts[2]);
    let n = (p1 - p0).cross(p2 - p0).normalize();
    let verts = [
        Vertex { position: pts[0], normal: n.to_array() },
        Vertex { position: pts[1], normal: n.to_array() },
        Vertex { position: pts[2], normal: n.to_array() },
        Vertex { position: pts[3], normal: n.to_array() },
    ];
    scene.push_mesh(&verts, &[0, 1, 2, 0, 2, 3], &[], &[], Mat4::IDENTITY, mat_idx);

    let m = &scene.materials[mat_idx as usize];
    let to64 = |v: [f32; 3]| [v[0] as f64, v[1] as f64, v[2] as f64];
    let n64 = to64(n.to_array());
    let alb = to64(m.base_color);
    let em = to64(m.emissive);
    cpu_tris.push(CpuTri { p0: to64(pts[0]), p1: to64(pts[1]), p2: to64(pts[2]), n: n64, albedo: alb, emissive: em });
    cpu_tris.push(CpuTri { p0: to64(pts[0]), p1: to64(pts[2]), p2: to64(pts[3]), n: n64, albedo: alb, emissive: em });
}

fn build_cornell_box() -> (ReferencePtScene, Vec<CpuTri>) {
    // Classic Cornell Box coordinates (scaled by 1/555 to meters, right-handed Y-up)
    let s = 1.0_f32 / 555.0;
    let p = |x: f32, y: f32, z: f32| [x * s, y * s, z * s];

    // Standard Cornell camera: eye=(278, 273, -800), looking toward +Z (278, 273, 0)
    // Right-handed look_at with up=(0,1,0): +X is to the LEFT of the camera, 0 is to the RIGHT!
    let camera = Camera {
        eye: p(278.0, 273.0, -800.0),
        target: p(278.0, 273.0, 0.0),
        up: [0.0, 1.0, 0.0],
        fovy_deg: 39.3077,
        znear: 0.01,
        zfar: 20.0,
    };
    let mut scene = ReferencePtScene::new(
        camera,
        ReferenceEnv::Uniform([0.0, 0.0, 0.0]),
        ReferenceBackground::SolidClear([0.0, 0.0, 0.0]),
    );
    // Materials: 0=white, 1=red, 2=green, 3=light
    scene.materials.push(ReferenceMaterial::pure_lambertian([0.725, 0.71, 0.68]));
    scene.materials.push(ReferenceMaterial::pure_lambertian([0.63, 0.065, 0.05]));
    scene.materials.push(ReferenceMaterial::pure_lambertian([0.14, 0.45, 0.091]));
    scene.materials.push(ReferenceMaterial::emissive([17.0, 12.0, 4.0], false));

    let mut cpu_tris = Vec::new();
    // Floor (normal +Y)
    push_quad(&mut scene, &mut cpu_tris, [p(552.8, 0.0, 0.0), p(0.0, 0.0, 0.0), p(0.0, 0.0, 559.2), p(549.6, 0.0, 559.2)], 0);
    // Ceiling (normal -Y)
    push_quad(&mut scene, &mut cpu_tris, [p(556.0, 548.8, 0.0), p(556.0, 548.8, 559.2), p(0.0, 548.8, 559.2), p(0.0, 548.8, 0.0)], 0);
    // Back wall (normal -Z)
    push_quad(&mut scene, &mut cpu_tris, [p(549.6, 0.0, 559.2), p(0.0, 0.0, 559.2), p(0.0, 548.8, 559.2), p(556.0, 548.8, 559.2)], 0);
    // Right wall (x=0, green in standard view looking +Z, or red depending on handedness; red at x=555, green at x=0)
    // Right wall at x=0 (normal +X, green)
    push_quad(&mut scene, &mut cpu_tris, [p(0.0, 0.0, 559.2), p(0.0, 0.0, 0.0), p(0.0, 548.8, 0.0), p(0.0, 548.8, 559.2)], 2);
    // Left wall at x=555 (normal -X, red)
    push_quad(&mut scene, &mut cpu_tris, [p(552.8, 0.0, 0.0), p(549.6, 0.0, 559.2), p(556.0, 548.8, 559.2), p(556.0, 548.8, 0.0)], 1);
    // Ceiling area light (normal -Y, slightly below ceiling at y=548.7)
    push_quad(&mut scene, &mut cpu_tris, [p(343.0, 548.7, 227.0), p(343.0, 548.7, 332.0), p(213.0, 548.7, 332.0), p(213.0, 548.7, 227.0)], 3);

    // Short block (white)
    push_quad(&mut scene, &mut cpu_tris, [p(130.0, 165.0, 65.0), p(82.0, 165.0, 225.0), p(240.0, 165.0, 272.0), p(290.0, 165.0, 114.0)], 0);
    push_quad(&mut scene, &mut cpu_tris, [p(290.0, 0.0, 114.0), p(290.0, 165.0, 114.0), p(240.0, 165.0, 272.0), p(240.0, 0.0, 272.0)], 0);
    push_quad(&mut scene, &mut cpu_tris, [p(130.0, 0.0, 65.0), p(130.0, 165.0, 65.0), p(290.0, 165.0, 114.0), p(290.0, 0.0, 114.0)], 0);
    push_quad(&mut scene, &mut cpu_tris, [p(82.0, 0.0, 225.0), p(82.0, 165.0, 225.0), p(130.0, 165.0, 65.0), p(130.0, 0.0, 65.0)], 0);
    push_quad(&mut scene, &mut cpu_tris, [p(240.0, 0.0, 272.0), p(240.0, 165.0, 272.0), p(82.0, 165.0, 225.0), p(82.0, 0.0, 225.0)], 0);

    // Tall block (white)
    push_quad(&mut scene, &mut cpu_tris, [p(423.0, 330.0, 247.0), p(265.0, 330.0, 296.0), p(314.0, 330.0, 456.0), p(472.0, 330.0, 406.0)], 0);
    push_quad(&mut scene, &mut cpu_tris, [p(423.0, 0.0, 247.0), p(423.0, 330.0, 247.0), p(472.0, 330.0, 406.0), p(472.0, 0.0, 406.0)], 0);
    push_quad(&mut scene, &mut cpu_tris, [p(472.0, 0.0, 406.0), p(472.0, 330.0, 406.0), p(314.0, 330.0, 456.0), p(314.0, 0.0, 456.0)], 0);
    push_quad(&mut scene, &mut cpu_tris, [p(314.0, 0.0, 456.0), p(314.0, 330.0, 456.0), p(265.0, 330.0, 296.0), p(265.0, 0.0, 296.0)], 0);
    push_quad(&mut scene, &mut cpu_tris, [p(265.0, 0.0, 296.0), p(265.0, 330.0, 296.0), p(423.0, 330.0, 247.0), p(423.0, 0.0, 247.0)], 0);

    (scene, cpu_tris)
}

// Independent double-precision CPU Monte Carlo path tracer for verifying the GPU Cornell Box
fn cpu_dot(a: [f64; 3], b: [f64; 3]) -> f64 { a[0]*b[0] + a[1]*b[1] + a[2]*b[2] }
fn cpu_sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] { [a[0]-b[0], a[1]-b[1], a[2]-b[2]] }
fn cpu_cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0]]
}
fn cpu_norm(a: [f64; 3]) -> [f64; 3] {
    let l = cpu_dot(a, a).sqrt().max(1e-12);
    [a[0]/l, a[1]/l, a[2]/l]
}

fn cpu_trace(tris: &[CpuTri], ro: [f64; 3], rd: [f64; 3]) -> Option<(f64, usize)> {
    let mut best_t = 1e9_f64;
    let mut best_i = None;
    for (i, tri) in tris.iter().enumerate() {
        let e1 = cpu_sub(tri.p1, tri.p0);
        let e2 = cpu_sub(tri.p2, tri.p0);
        let h = cpu_cross(rd, e2);
        let a = cpu_dot(e1, h);
        if a.abs() < 1e-10 { continue; }
        let f = 1.0 / a;
        let s = cpu_sub(ro, tri.p0);
        let u = f * cpu_dot(s, h);
        if !(0.0..=1.0).contains(&u) { continue; }
        let q = cpu_cross(s, e1);
        let v = f * cpu_dot(rd, q);
        if v < 0.0 || u + v > 1.0 { continue; }
        let t = f * cpu_dot(e2, q);
        if t > 1e-5 && t < best_t {
            best_t = t;
            best_i = Some(i);
        }
    }
    best_i.map(|i| (best_t, i))
}

fn cpu_ref_probe(tris: &[CpuTri], camera: &Camera, u_px: f64, v_px: f64, spp: u32, max_bounces: u32) -> [f64; 3] {
    let (vp, eye) = camera.view_proj(1.0);
    let inv_vp = vp.inverse();
    let ndc = glam::Vec4::new((u_px * 2.0 - 1.0) as f32, ((1.0 - v_px) * 2.0 - 1.0) as f32, 1.0, 1.0);
    let wp = inv_vp * ndc;
    let dir32 = (wp.truncate() / wp.w - eye).normalize();
    let ro0 = [eye.x as f64, eye.y as f64, eye.z as f64];
    let rd0 = [dir32.x as f64, dir32.y as f64, dir32.z as f64];

    let mut state: u64 = 0x9e3779b97f4a7c15 ^ ((u_px * 1000.0) as u64 * 1315423911);
    let mut rand = || -> f64 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((state >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    };

    let mut sum = [0.0_f64; 3];
    for _ in 0..spp {
        let mut ro = ro0;
        let mut rd = rd0;
        let mut thru = [1.0_f64; 3];
        let mut rad = [0.0_f64; 3];
        for _b in 0..=max_bounces {
            let Some((t, ti)) = cpu_trace(tris, ro, rd) else { break };
            let tri = &tris[ti];
            let front = cpu_dot(tri.n, rd) < 0.0;
            if front && (tri.emissive[0] > 0.0 || tri.emissive[1] > 0.0 || tri.emissive[2] > 0.0) {
                for c in 0..3 { rad[c] += thru[c] * tri.emissive[c]; }
            }
            if !front { break; }
            let hit_p = [ro[0] + rd[0]*t, ro[1] + rd[1]*t, ro[2] + rd[2]*t];
            let n = tri.n;
            // Pure cosine hemisphere bounce (brute-force unbiased reference)
            let u1 = rand();
            let u2 = rand();
            let r = u1.sqrt();
            let phi = 2.0 * std::f64::consts::PI * u2;
            let up = if n[1].abs() > 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
            let tx = cpu_norm(cpu_cross(up, n));
            let bx = cpu_cross(n, tx);
            let lx = r * phi.cos();
            let ly = r * phi.sin();
            let lz = (1.0 - u1).max(0.0).sqrt();
            rd = cpu_norm([
                tx[0]*lx + bx[0]*ly + n[0]*lz,
                tx[1]*lx + bx[1]*ly + n[1]*lz,
                tx[2]*lx + bx[2]*ly + n[2]*lz,
            ]);
            ro = [hit_p[0] + n[0]*1e-4, hit_p[1] + n[1]*1e-4, hit_p[2] + n[2]*1e-4];
            for c in 0..3 { thru[c] *= tri.albedo[c]; }
        }
        for c in 0..3 { sum[c] += rad[c]; }
    }
    sum.map(|v| v / spp as f64)
}

fn patch_mean(out: &ReferencePtOutput, u: f64, v: f64, half_px: i32) -> [f64; 3] {
    let cx = (u * out.width as f64) as i32;
    let cy = (v * out.height as f64) as i32;
    let mut sum = [0.0_f64; 3];
    let mut n = 0usize;
    for dy in -half_px..=half_px {
        for dx in -half_px..=half_px {
            let x = (cx + dx).clamp(0, out.width as i32 - 1) as u32;
            let y = (cy + dy).clamp(0, out.height as i32 - 1) as u32;
            let p = out.linear_rgba32f[(y * out.width + x) as usize];
            for c in 0..3 { sum[c] += p[c] as f64; }
            n += 1;
        }
    }
    sum.map(|s| s / n as f64)
}

#[test]
fn cornell_box_matches_published_reference() {
    let Some((device, queue, info, _)) = require_rt_gpu() else {
        return;
    };
    let (scene, cpu_tris) = build_cornell_box();
    let cfg = ReferencePtConfig {
        width: 128,
        height: 128,
        spp: 512,
        samples_per_batch: 16,
        max_bounces: 12,
        seed: 101,
        tone_map: ToneMap::AcesFilmic,
        exposure: 1.0,
    };
    let out = render_reference_scene_on_device(&device, &queue, &info, &scene, &cfg)
        .expect("render cornell box");

    // Project exact 3D world points through camera view_proj to get exact screen (u, v)
    let (vp, _) = scene.camera.view_proj(1.0);
    let proj_uv = |wx: f32, wy: f32, wz: f32| -> (f64, f64) {
        let s = 1.0_f32 / 555.0;
        let clip = vp * glam::Vec4::new(wx * s, wy * s, wz * s, 1.0);
        let ndc = clip.truncate() / clip.w;
        ((ndc.x as f64) * 0.5 + 0.5, 0.5 - (ndc.y as f64) * 0.5)
    };

    // 7 canonical radiometric probes across the Cornell Box
    let em_uv = proj_uv(278.0, 548.7, 279.5);
    let ceil_uv = proj_uv(110.0, 548.8, 280.0);
    let back_uv = proj_uv(278.0, 380.0, 559.2);
    let floor_uv = proj_uv(278.0, 0.0, 120.0);
    let red_uv = proj_uv(552.0, 274.0, 280.0);
    let green_uv = proj_uv(0.0, 274.0, 280.0);
    // White tall box face facing the red wall (+X side at x=423..472)
    let bleed_uv = proj_uv(448.0, 180.0, 326.0);

    let probes: &[(&str, (f64, f64))] = &[
        ("ceiling_emitter", em_uv),
        ("ceiling_indirect", ceil_uv),
        ("back_wall_upper", back_uv),
        ("floor_front", floor_uv),
        ("red_left_wall", red_uv),
        ("green_right_wall", green_uv),
        ("tall_box_red_bleed", bleed_uv),
    ];

    for &(name, (u, v)) in probes {
        let gpu_rgb = patch_mean(&out, u, v, 1);
        let cpu_rgb = cpu_ref_probe(&cpu_tris, &scene.camera, u, v, 32768, 12);
        println!(
            "Cornell probe {:<20} ({u:.3},{v:.3}): GPU=[{:.3}, {:.3}, {:.3}]  CPU_f64=[{:.3}, {:.3}, {:.3}]",
            name, gpu_rgb[0], gpu_rgb[1], gpu_rgb[2], cpu_rgb[0], cpu_rgb[1], cpu_rgb[2]
        );
        for c in 0..3 {
            let err = (gpu_rgb[c] - cpu_rgb[c]).abs();
            let tol = (cpu_rgb[c].abs() * 0.06).max(0.035);
            assert!(
                err <= tol,
                "Cornell probe {name} ch={c}: GPU={:.4} vs CPU_f64={:.4} (err={:.4} > tol={:.4})",
                gpu_rgb[c], cpu_rgb[c], err, tol
            );
        }
    }

    // Explicit physical assertions:
    // 1. Ceiling emitter radiance matches [17, 12, 4] within 1%
    let em = patch_mean(&out, em_uv.0, em_uv.1, 0);
    assert!(
        (em[0] - 17.0).abs() < 0.2 && (em[1] - 12.0).abs() < 0.2 && (em[2] - 4.0).abs() < 0.1,
        "ceiling emitter radiance mismatch: {:?}",
        em
    );
    // 2. Multi-bounce indirect GI illuminates the ceiling (unlit by direct light!)
    let ceil_ind = patch_mean(&out, ceil_uv.0, ceil_uv.1, 1);
    assert!(
        ceil_ind[0] > 0.06 && ceil_ind[1] > 0.04,
        "ceiling indirect GI too dark: {:?}",
        ceil_ind
    );
    // 3. Red wall color bleed onto white tall box (R strongly dominates G and B)
    let bleed = patch_mean(&out, bleed_uv.0, bleed_uv.1, 1);
    assert!(
        bleed[0] > bleed[1] * 4.0 && bleed[1] > bleed[2],
        "expected strong red GI color bleed on tall box: {:?}",
        bleed
    );
}

#[test]
fn two_consecutive_reference_runs_agree_within_noise() {
    let Some((device, queue, info, _)) = require_rt_gpu() else {
        return;
    };
    let (scene, _) = build_cornell_box();
    let cfg1 = ReferencePtConfig {
        width: 128,
        height: 128,
        spp: 256,
        samples_per_batch: 16,
        max_bounces: 8,
        seed: 1,
        tone_map: ToneMap::AcesFilmic,
        exposure: 1.0,
    };
    let cfg2 = ReferencePtConfig { seed: 2, ..cfg1 };
    let run1 = render_reference_scene_on_device(&device, &queue, &info, &scene, &cfg1)
        .expect("ref run 1");
    let run2 = render_reference_scene_on_device(&device, &queue, &info, &scene, &cfg2)
        .expect("ref run 2");

    let mut mse_srgb = 0.0_f64;
    for (a, b) in run1.srgb_rgba8.chunks_exact(4).zip(run2.srgb_rgba8.chunks_exact(4)) {
        for c in 0..3 {
            let d = (a[c] as f64 - b[c] as f64) / 255.0;
            mse_srgb += d * d;
        }
    }
    mse_srgb /= (run1.width as usize * run1.height as usize * 3) as f64;
    let psnr_db = if mse_srgb > 0.0 { -10.0 * mse_srgb.log10() } else { 99.0 };
    let rmse_srgb = mse_srgb.sqrt();
    println!(
        "Two consecutive Cornell Box reference runs (256 SPP): sRGB RMSE={rmse_srgb:.5}, PSNR={psnr_db:.2} dB"
    );
    assert!(
        psnr_db > 32.0,
        "consecutive reference runs too noisy: PSNR={psnr_db:.2} dB"
    );
}

#[test]
fn white_furnace_panorama_mis_uniform_within_1_percent() {
    let Some((device, queue, info, _)) = require_rt_gpu() else {
        return;
    };
    let camera = Camera {
        eye: [0.0, 0.0, 3.0],
        target: [0.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 45.0,
        znear: 0.05,
        zfar: 100.0,
    };
    let pw = 64u32;
    let ph = 32u32;
    let mut scene = ReferencePtScene::new(
        camera,
        ReferenceEnv::Panorama {
            width: pw,
            height: ph,
            rgb: vec![[1.0, 1.0, 1.0]; (pw * ph) as usize],
            intensity: 1.0,
            yaw_deg: 27.5,
        },
        ReferenceBackground::Environment,
    );
    scene.materials.push(ReferenceMaterial {
        base_color: [1.0, 1.0, 1.0],
        metallic: 0.0,
        roughness: 1.0,
        ior: 1.5,
        ..Default::default()
    });
    let (verts, idxs) = build_uv_sphere(1.0, 48, 64);
    scene.push_mesh(&verts, &idxs, &[], &[], Mat4::IDENTITY, 0);

    let cfg = ReferencePtConfig {
        width: 128,
        height: 128,
        spp: 256,
        samples_per_batch: 16,
        max_bounces: 8,
        seed: 7,
        tone_map: ToneMap::AcesFilmic,
        exposure: 1.0,
    };
    let out = render_reference_scene_on_device(&device, &queue, &info, &scene, &cfg)
        .expect("render panorama furnace");
    let report = validate_furnace_output(128, 128, &out.linear_rgba32f, 0.01, 0.03)
        .expect("Panorama MIS white furnace must stay uniform within 1%");
    println!(
        "Panorama MIS white furnace (64x32 uniform, yaw=27.5deg, 256 SPP): mean={:.5}/{:.5}/{:.5} center={:.5} limb={:.5} std={:.5} ({:.1} ms)",
        report.mean_rgb[0],
        report.mean_rgb[1],
        report.mean_rgb[2],
        report.center_rgb[0],
        report.limb_rgb[0],
        report.std_luma,
        out.stats.render_ms
    );
}
