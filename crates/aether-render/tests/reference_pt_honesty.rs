//! Automated GPU honesty & radiometry tests for `OfflineReferencePathTracer`.
//!
//! Law 4 (`docs/MASTER_PLAN.md`): These tests MUST run and fail loudly on any machine
//! with a hardware ray-query GPU (e.g. RTX 5060 Ti). They print `SKIPPED: <reason>`
//! ONLY on machines lacking a hardware ray-query GPU adapter (and panic even then if
//! `AETHER_REQUIRE_GPU=1` is set).

use aether_render::{
    open_rt_device_for_reference, render_reference_scene_on_device, Camera, ClearColor,
    HdrEnvironment, Light, PathTracerConfig, PointLight, ReferenceBackground, ReferenceEnv,
    ReferenceMaterial, ReferencePointLight, ReferencePtConfig, ReferencePtOutput, ReferencePtScene,
    RenderEntityDesc, RenderError, RenderMaterialDesc, RenderMaterialHandle, RenderMeshAsset,
    RenderMeshHandle, RenderSceneSnapshot, Renderer, ToneMap, Vertex,
};
use glam::{Mat4, Vec3};
use std::f32::consts::PI;

fn require_rt_gpu() -> Option<(wgpu::Device, wgpu::Queue, wgpu::AdapterInfo, wgpu::Backends)> {
    for backend in [wgpu::Backends::VULKAN, wgpu::Backends::DX12] {
        match open_rt_device_for_reference(backend) {
            Ok((device, queue, info)) => return Some((device, queue, info, backend)),
            Err(RenderError::NoAdapter) => continue,
            Err(other) => {
                panic!(
                    "Hardware ray-query adapter was found on {backend:?}, \
                     but opening the device failed: {other:?}"
                );
            }
        }
    }
    if std::env::var("AETHER_REQUIRE_GPU").is_ok() {
        panic!(
            "AETHER_REQUIRE_GPU is set, but no adapter supporting EXPERIMENTAL_RAY_QUERY was found"
        );
    }
    println!("SKIPPED: no adapter supporting EXPERIMENTAL_RAY_QUERY available");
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
#[ignore = "audits legacy PathTracerConfig; run explicitly with --ignored"]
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
        .as_chunks::<8>()
        .0
        .iter()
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
    println!(
        "Existing PathTracerConfig white-furnace audit result: {:?}",
        audit.as_ref().err()
    );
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
    let rep_pbr =
        validate_furnace_output(cfg.width, cfg.height, &out_pbr.linear_rgba32f, 0.01, 0.03)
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
        Vertex {
            position: pts[0],
            normal: n.to_array(),
        },
        Vertex {
            position: pts[1],
            normal: n.to_array(),
        },
        Vertex {
            position: pts[2],
            normal: n.to_array(),
        },
        Vertex {
            position: pts[3],
            normal: n.to_array(),
        },
    ];
    scene.push_mesh(
        &verts,
        &[0, 1, 2, 0, 2, 3],
        &[],
        &[],
        Mat4::IDENTITY,
        mat_idx,
    );

    let m = &scene.materials[mat_idx as usize];
    let to64 = |v: [f32; 3]| [v[0] as f64, v[1] as f64, v[2] as f64];
    let n64 = to64(n.to_array());
    let alb = to64(m.base_color);
    let em = to64(m.emissive);
    cpu_tris.push(CpuTri {
        p0: to64(pts[0]),
        p1: to64(pts[1]),
        p2: to64(pts[2]),
        n: n64,
        albedo: alb,
        emissive: em,
    });
    cpu_tris.push(CpuTri {
        p0: to64(pts[0]),
        p1: to64(pts[2]),
        p2: to64(pts[3]),
        n: n64,
        albedo: alb,
        emissive: em,
    });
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
    scene
        .materials
        .push(ReferenceMaterial::pure_lambertian([0.725, 0.71, 0.68]));
    scene
        .materials
        .push(ReferenceMaterial::pure_lambertian([0.63, 0.065, 0.05]));
    scene
        .materials
        .push(ReferenceMaterial::pure_lambertian([0.14, 0.45, 0.091]));
    scene
        .materials
        .push(ReferenceMaterial::emissive([17.0, 12.0, 4.0], false));

    let mut cpu_tris = Vec::new();
    // Floor (normal +Y)
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(552.8, 0.0, 0.0),
            p(0.0, 0.0, 0.0),
            p(0.0, 0.0, 559.2),
            p(549.6, 0.0, 559.2),
        ],
        0,
    );
    // Ceiling (normal -Y)
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(556.0, 548.8, 0.0),
            p(556.0, 548.8, 559.2),
            p(0.0, 548.8, 559.2),
            p(0.0, 548.8, 0.0),
        ],
        0,
    );
    // Back wall (normal -Z)
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(549.6, 0.0, 559.2),
            p(0.0, 0.0, 559.2),
            p(0.0, 548.8, 559.2),
            p(556.0, 548.8, 559.2),
        ],
        0,
    );
    // Right wall (x=0, green in standard view looking +Z, or red depending on handedness; red at x=555, green at x=0)
    // Right wall at x=0 (normal +X, green)
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(0.0, 0.0, 559.2),
            p(0.0, 0.0, 0.0),
            p(0.0, 548.8, 0.0),
            p(0.0, 548.8, 559.2),
        ],
        2,
    );
    // Left wall at x=555 (normal -X, red)
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(552.8, 0.0, 0.0),
            p(549.6, 0.0, 559.2),
            p(556.0, 548.8, 559.2),
            p(556.0, 548.8, 0.0),
        ],
        1,
    );
    // Ceiling area light (normal -Y, slightly below ceiling at y=548.7)
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(343.0, 548.7, 227.0),
            p(343.0, 548.7, 332.0),
            p(213.0, 548.7, 332.0),
            p(213.0, 548.7, 227.0),
        ],
        3,
    );

    // Short block (white)
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(130.0, 165.0, 65.0),
            p(82.0, 165.0, 225.0),
            p(240.0, 165.0, 272.0),
            p(290.0, 165.0, 114.0),
        ],
        0,
    );
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(290.0, 0.0, 114.0),
            p(290.0, 165.0, 114.0),
            p(240.0, 165.0, 272.0),
            p(240.0, 0.0, 272.0),
        ],
        0,
    );
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(130.0, 0.0, 65.0),
            p(130.0, 165.0, 65.0),
            p(290.0, 165.0, 114.0),
            p(290.0, 0.0, 114.0),
        ],
        0,
    );
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(82.0, 0.0, 225.0),
            p(82.0, 165.0, 225.0),
            p(130.0, 165.0, 65.0),
            p(130.0, 0.0, 65.0),
        ],
        0,
    );
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(240.0, 0.0, 272.0),
            p(240.0, 165.0, 272.0),
            p(82.0, 165.0, 225.0),
            p(82.0, 0.0, 225.0),
        ],
        0,
    );

    // Tall block (white)
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(423.0, 330.0, 247.0),
            p(265.0, 330.0, 296.0),
            p(314.0, 330.0, 456.0),
            p(472.0, 330.0, 406.0),
        ],
        0,
    );
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(423.0, 0.0, 247.0),
            p(423.0, 330.0, 247.0),
            p(472.0, 330.0, 406.0),
            p(472.0, 0.0, 406.0),
        ],
        0,
    );
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(472.0, 0.0, 406.0),
            p(472.0, 330.0, 406.0),
            p(314.0, 330.0, 456.0),
            p(314.0, 0.0, 456.0),
        ],
        0,
    );
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(314.0, 0.0, 456.0),
            p(314.0, 330.0, 456.0),
            p(265.0, 330.0, 296.0),
            p(265.0, 0.0, 296.0),
        ],
        0,
    );
    push_quad(
        &mut scene,
        &mut cpu_tris,
        [
            p(265.0, 0.0, 296.0),
            p(265.0, 330.0, 296.0),
            p(423.0, 330.0, 247.0),
            p(423.0, 0.0, 247.0),
        ],
        0,
    );

    (scene, cpu_tris)
}

// Independent double-precision CPU Monte Carlo path tracer for verifying the GPU Cornell Box
fn cpu_dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cpu_sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cpu_cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn cpu_norm(a: [f64; 3]) -> [f64; 3] {
    let l = cpu_dot(a, a).sqrt().max(1e-12);
    [a[0] / l, a[1] / l, a[2] / l]
}

fn cpu_trace(tris: &[CpuTri], ro: [f64; 3], rd: [f64; 3]) -> Option<(f64, usize)> {
    let mut best_t = 1e9_f64;
    let mut best_i = None;
    for (i, tri) in tris.iter().enumerate() {
        let e1 = cpu_sub(tri.p1, tri.p0);
        let e2 = cpu_sub(tri.p2, tri.p0);
        let h = cpu_cross(rd, e2);
        let a = cpu_dot(e1, h);
        if a.abs() < 1e-10 {
            continue;
        }
        let f = 1.0 / a;
        let s = cpu_sub(ro, tri.p0);
        let u = f * cpu_dot(s, h);
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let q = cpu_cross(s, e1);
        let v = f * cpu_dot(rd, q);
        if v < 0.0 || u + v > 1.0 {
            continue;
        }
        let t = f * cpu_dot(e2, q);
        if t > 1e-5 && t < best_t {
            best_t = t;
            best_i = Some(i);
        }
    }
    best_i.map(|i| (best_t, i))
}

fn cpu_ref_probe(
    tris: &[CpuTri],
    camera: &Camera,
    u_px: f64,
    v_px: f64,
    spp: u32,
    max_bounces: u32,
) -> [f64; 3] {
    let (vp, eye) = camera.view_proj(1.0);
    let inv_vp = vp.inverse();
    let ndc = glam::Vec4::new(
        (u_px * 2.0 - 1.0) as f32,
        ((1.0 - v_px) * 2.0 - 1.0) as f32,
        1.0,
        1.0,
    );
    let wp = inv_vp * ndc;
    let dir32 = (wp.truncate() / wp.w - eye).normalize();
    let ro0 = [eye.x as f64, eye.y as f64, eye.z as f64];
    let rd0 = [dir32.x as f64, dir32.y as f64, dir32.z as f64];

    let mut state: u64 = 0x9e3779b97f4a7c15 ^ ((u_px * 1000.0) as u64 * 1315423911);
    let mut rand = || -> f64 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    };

    let mut sum = [0.0_f64; 3];
    for _ in 0..spp {
        let mut ro = ro0;
        let mut rd = rd0;
        let mut thru = [1.0_f64; 3];
        let mut rad = [0.0_f64; 3];
        for _b in 0..=max_bounces {
            let Some((t, ti)) = cpu_trace(tris, ro, rd) else {
                break;
            };
            let tri = &tris[ti];
            let front = cpu_dot(tri.n, rd) < 0.0;
            if front && (tri.emissive[0] > 0.0 || tri.emissive[1] > 0.0 || tri.emissive[2] > 0.0) {
                for c in 0..3 {
                    rad[c] += thru[c] * tri.emissive[c];
                }
            }
            if !front {
                break;
            }
            let hit_p = [ro[0] + rd[0] * t, ro[1] + rd[1] * t, ro[2] + rd[2] * t];
            let n = tri.n;
            // Pure cosine hemisphere bounce (brute-force unbiased reference)
            let u1 = rand();
            let u2 = rand();
            let r = u1.sqrt();
            let phi = 2.0 * std::f64::consts::PI * u2;
            let up = if n[1].abs() > 0.9 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            };
            let tx = cpu_norm(cpu_cross(up, n));
            let bx = cpu_cross(n, tx);
            let lx = r * phi.cos();
            let ly = r * phi.sin();
            let lz = (1.0 - u1).max(0.0).sqrt();
            rd = cpu_norm([
                tx[0] * lx + bx[0] * ly + n[0] * lz,
                tx[1] * lx + bx[1] * ly + n[1] * lz,
                tx[2] * lx + bx[2] * ly + n[2] * lz,
            ]);
            ro = [
                hit_p[0] + n[0] * 1e-4,
                hit_p[1] + n[1] * 1e-4,
                hit_p[2] + n[2] * 1e-4,
            ];
            for (t_ch, a_ch) in thru.iter_mut().zip(tri.albedo) {
                *t_ch *= a_ch;
            }
        }
        for c in 0..3 {
            sum[c] += rad[c];
        }
    }
    sum.map(|v| v / spp as f64)
}

fn patch_mean_and_se(
    out: &ReferencePtOutput,
    u: f64,
    v: f64,
    half_px: i32,
) -> ([f64; 3], [f64; 3]) {
    let cx = (u * out.width as f64) as i32;
    let cy = (v * out.height as f64) as i32;
    let mut samples: Vec<[f64; 3]> = Vec::new();
    for dy in -half_px..=half_px {
        for dx in -half_px..=half_px {
            let x = (cx + dx).clamp(0, out.width as i32 - 1) as u32;
            let y = (cy + dy).clamp(0, out.height as i32 - 1) as u32;
            let p = out.linear_rgba32f[(y * out.width + x) as usize];
            samples.push([p[0] as f64, p[1] as f64, p[2] as f64]);
        }
    }
    let n = samples.len().max(1) as f64;
    let mut mean = [0.0_f64; 3];
    for s in &samples {
        for c in 0..3 {
            mean[c] += s[c];
        }
    }
    for m in &mut mean {
        *m /= n;
    }
    let mut se = [0.0_f64; 3];
    if samples.len() > 1 {
        for c in 0..3 {
            let var = samples
                .iter()
                .map(|s| (s[c] - mean[c]).powi(2))
                .sum::<f64>()
                / (n - 1.0);
            se[c] = (var / n).sqrt();
        }
    }
    (mean, se)
}

/// Relative tolerance derived from measured per-probe sample standard error.
/// Guarantees that a +10% albedo gain fails on every lit channel (`ref_val >= 0.05`).
fn probe_relative_tolerance(ref_val: f64, measured_se: f64) -> f64 {
    let abs_ref = ref_val.abs();
    if abs_ref >= 0.05 {
        // Cap noise allowance below 8% so a 10% bias is always caught on every lit probe.
        (abs_ref * 0.05).max((3.5 * measured_se).min(abs_ref * 0.075))
    } else {
        (abs_ref * 0.12).max(3.5 * measured_se).max(0.004)
    }
}

type ProbeCheck<'a> = (&'a str, [f64; 3], [f64; 3], [f64; 3]);

fn check_cornell_probes(label: &str, probes: &[ProbeCheck<'_>]) -> Result<(), String> {
    for &(name, gpu_rgb, cpu_rgb, se_rgb) in probes {
        for c in 0..3 {
            let err = (gpu_rgb[c] - cpu_rgb[c]).abs();
            let tol = probe_relative_tolerance(cpu_rgb[c], se_rgb[c]);
            if err > tol {
                return Err(format!(
                    "{label} probe {name} ch={c}: GPU={:.4} vs CPU_f64={:.4} (err={:.4} > tol={:.4}, se={:.4})",
                    gpu_rgb[c], cpu_rgb[c], err, tol, se_rgb[c]
                ));
            }
        }
    }
    Ok(())
}

#[test]
fn cornell_relative_tolerance_rejects_10_percent_albedo_gain() {
    // Representative Cornell Box probe reference values (emitter, indirect ceiling, back wall,
    // floor, red wall, green wall, red-bleed tall box) with typical 512-SPP patch SEs.
    let canonical: &[(&str, [f64; 3], [f64; 3])] = &[
        ("ceiling_emitter", [17.0, 12.0, 4.0], [0.001, 0.001, 0.001]),
        (
            "ceiling_indirect",
            [0.087, 0.069, 0.014],
            [0.0012, 0.0010, 0.0004],
        ),
        (
            "back_wall_upper",
            [0.308, 0.209, 0.061],
            [0.003, 0.002, 0.001],
        ),
        (
            "red_left_wall",
            [0.221, 0.014, 0.004],
            [0.002, 0.0005, 0.0002],
        ),
        (
            "green_right_wall",
            [0.050, 0.108, 0.007],
            [0.001, 0.0015, 0.0003],
        ),
        (
            "tall_box_red_bleed",
            [0.083, 0.007, 0.002],
            [0.0015, 0.0004, 0.0002],
        ),
    ];
    for &(name, cpu_rgb, se_rgb) in canonical {
        let biased_gpu = cpu_rgb.map(|v| v * 1.10);
        let res = check_cornell_probes("10%-gain-check", &[(name, biased_gpu, cpu_rgb, se_rgb)]);
        assert!(
            res.is_err(),
            "relative tolerance must fail on +10% albedo gain for probe {name}"
        );
    }
}

#[test]
fn cornell_box_lambertian_matches_cpu_f64_reference() {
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

    let (vp, _) = scene.camera.view_proj(1.0);
    let proj_uv = |wx: f32, wy: f32, wz: f32| -> (f64, f64) {
        let s = 1.0_f32 / 555.0;
        let clip = vp * glam::Vec4::new(wx * s, wy * s, wz * s, 1.0);
        let ndc = clip.truncate() / clip.w;
        ((ndc.x as f64) * 0.5 + 0.5, 0.5 - (ndc.y as f64) * 0.5)
    };

    let em_uv = proj_uv(278.0, 548.7, 279.5);
    let ceil_uv = proj_uv(110.0, 548.8, 280.0);
    let back_uv = proj_uv(278.0, 380.0, 559.2);
    let floor_uv = proj_uv(278.0, 0.0, 120.0);
    let red_uv = proj_uv(552.0, 274.0, 280.0);
    let green_uv = proj_uv(0.0, 274.0, 280.0);
    let bleed_uv = proj_uv(448.0, 180.0, 326.0);

    let probe_specs: &[(&str, (f64, f64))] = &[
        ("ceiling_emitter", em_uv),
        ("ceiling_indirect", ceil_uv),
        ("back_wall_upper", back_uv),
        ("floor_front", floor_uv),
        ("red_left_wall", red_uv),
        ("green_right_wall", green_uv),
        ("tall_box_red_bleed", bleed_uv),
    ];

    let mut measured = Vec::new();
    for &(name, (u, v)) in probe_specs {
        let (gpu_rgb, se_rgb) = patch_mean_and_se(&out, u, v, 1);
        let cpu_rgb = cpu_ref_probe(&cpu_tris, &scene.camera, u, v, 32768, 12);
        println!(
            "Cornell Lambertian {:<20} ({u:.3},{v:.3}): GPU=[{:.3}, {:.3}, {:.3}] +/- [{:.4},{:.4},{:.4}]  CPU_f64=[{:.3}, {:.3}, {:.3}]",
            name,
            gpu_rgb[0], gpu_rgb[1], gpu_rgb[2],
            se_rgb[0], se_rgb[1], se_rgb[2],
            cpu_rgb[0], cpu_rgb[1], cpu_rgb[2]
        );
        measured.push((name, gpu_rgb, cpu_rgb, se_rgb));
    }
    check_cornell_probes("Cornell Lambertian", &measured)
        .expect("Cornell Lambertian probe mismatch");

    let (em, _) = patch_mean_and_se(&out, em_uv.0, em_uv.1, 0);
    assert!(
        (em[0] - 17.0).abs() < 0.2 && (em[1] - 12.0).abs() < 0.2 && (em[2] - 4.0).abs() < 0.1,
        "ceiling emitter radiance mismatch: {:?}",
        em
    );
    let (ceil_ind, _) = patch_mean_and_se(&out, ceil_uv.0, ceil_uv.1, 1);
    assert!(
        ceil_ind[0] > 0.06 && ceil_ind[1] > 0.04,
        "ceiling indirect GI too dark: {:?}",
        ceil_ind
    );
    let (bleed, _) = patch_mean_and_se(&out, bleed_uv.0, bleed_uv.1, 1);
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
    let run1 =
        render_reference_scene_on_device(&device, &queue, &info, &scene, &cfg1).expect("ref run 1");
    let run2 =
        render_reference_scene_on_device(&device, &queue, &info, &scene, &cfg2).expect("ref run 2");

    let mut mse_srgb = 0.0_f64;
    for (a, b) in run1
        .srgb_rgba8
        .as_chunks::<4>()
        .0
        .iter()
        .zip(run2.srgb_rgba8.as_chunks::<4>().0.iter())
    {
        for c in 0..3 {
            let d = (a[c] as f64 - b[c] as f64) / 255.0;
            mse_srgb += d * d;
        }
    }
    mse_srgb /= (run1.width as usize * run1.height as usize * 3) as f64;
    let psnr_db = if mse_srgb > 0.0 {
        -10.0 * mse_srgb.log10()
    } else {
        99.0
    };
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

// ============================================================================
// Independent CPU f64 GGX + Kulla-Conty + Dielectric-Diffuse Reference Helpers
// (Covers the exact ior=1.5 path forced by ReferencePtScene::from_snapshot)
// ============================================================================

fn cpu_lambda_ggx(cos_t: f64, a2: f64) -> f64 {
    let c2 = (cos_t * cos_t).max(1.0e-7);
    0.5 * ((1.0 + a2 * (1.0 - c2) / c2).sqrt() - 1.0)
}

fn cpu_d_ggx(noh: f64, a2: f64) -> f64 {
    let d = noh * noh * (a2 - 1.0) + 1.0;
    a2 / (std::f64::consts::PI * d * d).max(1.0e-9)
}

fn cpu_fresnel_schlick(cos_t: f64, f0: [f64; 3]) -> [f64; 3] {
    let m = (1.0 - cos_t).clamp(0.0, 1.0);
    let m5 = m * m * m * m * m;
    [
        f0[0] + (1.0 - f0[0]) * m5,
        f0[1] + (1.0 - f0[1]) * m5,
        f0[2] + (1.0 - f0[2]) * m5,
    ]
}

fn cpu_sample_vndf_local(v: [f64; 3], a: f64, u1: f64, u2: f64) -> [f64; 3] {
    let vh = cpu_norm([a * v[0], a * v[1], v[2].max(1.0e-5)]);
    let lensq = vh[0] * vh[0] + vh[1] * vh[1];
    let t1 = if lensq > 1.0e-7 {
        let inv = lensq.sqrt().recip();
        [-vh[1] * inv, vh[0] * inv, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let t2 = cpu_cross(vh, t1);
    let r = u1.clamp(0.0, 0.999_999).sqrt();
    let phi = 2.0 * std::f64::consts::PI * u2;
    let p1 = r * phi.cos();
    let s = 0.5 * (1.0 + vh[2]);
    let p2 = (1.0 - s) * (1.0 - p1 * p1).max(0.0).sqrt() + s * (r * phi.sin());
    let pz = (1.0 - p1 * p1 - p2 * p2).max(0.0).sqrt();
    let nh = [
        p1 * t1[0] + p2 * t2[0] + pz * vh[0],
        p1 * t1[1] + p2 * t2[1] + pz * vh[1],
        p1 * t1[2] + p2 * t2[2] + pz * vh[2],
    ];
    cpu_norm([a * nh[0], a * nh[1], nh[2].max(0.0)])
}

/// Compute exact Kulla-Conty 1D LUT row (64 mu bins + hemispherical average) on CPU in f64 for one roughness.
struct CpuKcRow {
    roughness: f64,
    bins: [[f64; 3]; 64],
    avg: [f64; 3],
}

impl CpuKcRow {
    fn build(roughness: f64) -> Self {
        let r = roughness.clamp(0.015, 1.0);
        let a = (r * r).max(0.000_225);
        let a2 = a * a;
        let samples = 1024u32;
        let mut bins = [[0.0_f64; 3]; 64];
        for (x, bin) in bins.iter_mut().enumerate() {
            let nov = ((x as f64 + 0.5) / 64.0).clamp(1.0e-3, 1.0);
            let v = [(1.0 - nov * nov).max(0.0).sqrt(), 0.0, nov];
            let lam_v = cpu_lambda_ggx(nov, a2);
            let mut e_ss = 0.0;
            let mut f_scale = 0.0;
            let mut f_bias = 0.0;
            for i in 0..samples {
                let u1 = (i as f64 + 0.5) / samples as f64;
                let u2 = (i.reverse_bits() as f64 + 0.5) * 2.328_306_436_538_696_3e-10;
                let h = cpu_sample_vndf_local(v, a, u1, u2);
                let voh = cpu_dot(v, h).clamp(0.0, 1.0);
                let l_z = 2.0 * voh * h[2] - v[2];
                if l_z > 1.0e-5 {
                    let lam_l = cpu_lambda_ggx(l_z, a2);
                    let w = (1.0 + lam_v) / (1.0 + lam_v + lam_l);
                    let om5 = (1.0 - voh).powi(5);
                    e_ss += w;
                    f_scale += (1.0 - om5) * w;
                    f_bias += om5 * w;
                }
            }
            let inv = 1.0 / samples as f64;
            *bin = [e_ss * inv, f_scale * inv, f_bias * inv];
        }
        let mut avg = [0.0_f64; 3];
        let dmu = 1.0 / 64.0;
        for (x, bin) in bins.iter().enumerate() {
            let mu = (x as f64 + 0.5) * dmu;
            let w = 2.0 * mu * dmu;
            for c in 0..3 {
                avg[c] += bin[c] * w;
            }
        }
        Self {
            roughness: r,
            bins,
            avg,
        }
    }

    fn sample(&self, nov: f64) -> [f64; 3] {
        let fx = (nov * 64.0 - 0.5).clamp(0.0, 63.0);
        let x0 = fx.floor() as usize;
        let x1 = (x0 + 1).min(63);
        let tx = fx - x0 as f64;
        [
            self.bins[x0][0] * (1.0 - tx) + self.bins[x1][0] * tx,
            self.bins[x0][1] * (1.0 - tx) + self.bins[x1][1] * tx,
            self.bins[x0][2] * (1.0 - tx) + self.bins[x1][2] * tx,
        ]
    }
}

fn cpu_eval_ggx_kc_bsdf(
    n: [f64; 3],
    v: [f64; 3],
    l: [f64; 3],
    albedo: [f64; 3],
    metallic: f64,
    ior: f64,
    kc: &CpuKcRow,
) -> [f64; 3] {
    let nol = cpu_dot(n, l);
    let nov = cpu_dot(n, v);
    if nol <= 1.0e-5 || nov <= 1.0e-5 {
        return [0.0; 3];
    }
    let inv_pi = std::f64::consts::FRAC_1_PI;
    let a = (kc.roughness * kc.roughness).max(0.000_225);
    let a2 = a * a;
    let r0 = (ior - 1.0) / (ior + 1.0);
    let f0_d = (r0 * r0).clamp(0.0, 0.5);
    let f0 = [
        f0_d * (1.0 - metallic) + albedo[0] * metallic,
        f0_d * (1.0 - metallic) + albedo[1] * metallic,
        f0_d * (1.0 - metallic) + albedo[2] * metallic,
    ];
    let h = cpu_norm([v[0] + l[0], v[1] + l[1], v[2] + l[2]]);
    let noh = cpu_dot(n, h).max(0.0);
    let voh = cpu_dot(v, h).clamp(0.0, 1.0);
    let d = cpu_d_ggx(noh, a2);
    let lam_v = cpu_lambda_ggx(nov, a2);
    let lam_l = cpu_lambda_ggx(nol, a2);
    let g2 = 1.0 / (1.0 + lam_v + lam_l);
    let f_schlick = cpu_fresnel_schlick(voh, f0);
    let denom_ss = (4.0 * nov * nol).max(1.0e-7);

    let lut_o = kc.sample(nov);
    let lut_i = kc.sample(nol);
    let e_o = lut_o[0];
    let e_i = lut_i[0];
    let e_avg = kc.avg[0];
    let one_minus_eavg = (1.0 - e_avg).max(0.0);

    let mut out = [0.0_f64; 3];
    for c in 0..3 {
        let f_ss = d * g2 * f_schlick[c] / denom_ss;
        let f_avg = f0[c] + (1.0 - f0[c]) / 21.0;
        let f_ms = (f_avg * f_avg * e_avg) / (1.0 - f_avg * (1.0 - e_avg)).max(1.0e-5);
        let spec_ms = if one_minus_eavg > 1.0e-5 {
            f_ms * (1.0 - e_o).max(0.0) * (1.0 - e_i).max(0.0)
                / (std::f64::consts::PI * one_minus_eavg)
        } else {
            0.0
        };
        let f_diff = if metallic < 0.9999 {
            let fss_o = lut_o[1] * f0[c] + lut_o[2];
            let fss_i = lut_i[1] * f0[c] + lut_i[2];
            let fss_avg = kc.avg[1] * f0[c] + kc.avg[2];
            let r_spec_o = (fss_o + f_ms * (1.0 - e_o).max(0.0)).clamp(0.0, 1.0);
            let r_spec_i = (fss_i + f_ms * (1.0 - e_i).max(0.0)).clamp(0.0, 1.0);
            let r_spec_avg = (fss_avg + f_ms * one_minus_eavg).clamp(0.0, 1.0);
            let t_o = (1.0 - r_spec_o).max(0.0);
            let t_i = (1.0 - r_spec_i).max(0.0);
            let denom = (1.0 - albedo[c] * r_spec_avg).max(1.0e-4);
            (1.0 - metallic) * (albedo[c] * inv_pi) * (t_o * t_i) / denom
        } else {
            0.0
        };
        out[c] = f_ss + spec_ms + f_diff;
    }
    out
}

fn cpu_ref_probe_ior15(
    tris: &[CpuTri],
    cam: &Camera,
    u: f64,
    v: f64,
    spp: u32,
    max_bounces: u32,
    kc: &CpuKcRow,
) -> [f64; 3] {
    let (vp, _) = cam.view_proj(1.0);
    let inv_vp = vp.inverse();
    let ndc = glam::Vec4::new(
        (u * 2.0 - 1.0) as f32,
        ((1.0 - v) * 2.0 - 1.0) as f32,
        1.0,
        1.0,
    );
    let wp = inv_vp * ndc;
    let eye = [cam.eye[0] as f64, cam.eye[1] as f64, cam.eye[2] as f64];
    let far = [
        (wp.x / wp.w) as f64,
        (wp.y / wp.w) as f64,
        (wp.z / wp.w) as f64,
    ];
    let ray_d0 = cpu_norm([far[0] - eye[0], far[1] - eye[1], far[2] - eye[2]]);
    let mut rng: u64 =
        0x9e37_79b9_7f4a_7c15 ^ ((u.to_bits().wrapping_mul(0xbf58_476d_1ce4_e5b9)) ^ v.to_bits());
    let mut rand = || -> f64 {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((rng >> 11) as f64) * (1.0 / (1u64 << 53) as f64)
    };
    let mut sum = [0.0_f64; 3];
    for _ in 0..spp {
        let mut ro = eye;
        let mut rd = ray_d0;
        let mut thru = [1.0_f64; 3];
        let mut rad = [0.0_f64; 3];
        for _ in 0..=max_bounces {
            let Some((best_t, hi)) = cpu_trace(tris, ro, rd) else {
                break;
            };
            let tri = &tris[hi];
            let front = cpu_dot(tri.n, rd) < 0.0;
            if front && (tri.emissive[0] > 0.0 || tri.emissive[1] > 0.0 || tri.emissive[2] > 0.0) {
                for c in 0..3 {
                    rad[c] += thru[c] * tri.emissive[c];
                }
            }
            if !front {
                break;
            }
            let hit_p = [
                ro[0] + rd[0] * best_t,
                ro[1] + rd[1] * best_t,
                ro[2] + rd[2] * best_t,
            ];
            let n = tri.n;
            let view = [-rd[0], -rd[1], -rd[2]];
            // Cosine-weighted hemisphere sampling (exact unbiased estimator for smooth roughness=1.0 dielectric)
            let u1 = rand();
            let u2 = rand();
            let r = u1.sqrt();
            let phi = 2.0 * std::f64::consts::PI * u2;
            let up = if n[1].abs() > 0.9 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            };
            let tx = cpu_norm(cpu_cross(up, n));
            let bx = cpu_cross(n, tx);
            let lx = r * phi.cos();
            let ly = r * phi.sin();
            let lz = (1.0 - u1).max(0.0).sqrt();
            let next_d = cpu_norm([
                tx[0] * lx + bx[0] * ly + n[0] * lz,
                tx[1] * lx + bx[1] * ly + n[1] * lz,
                tx[2] * lx + bx[2] * ly + n[2] * lz,
            ]);
            let nol = cpu_dot(n, next_d);
            if nol <= 1.0e-5 {
                break;
            }
            let f = cpu_eval_ggx_kc_bsdf(n, view, next_d, tri.albedo, 0.0, 1.5, kc);
            let pdf = nol * std::f64::consts::FRAC_1_PI;
            for c in 0..3 {
                thru[c] *= (f[c] * nol) / pdf;
            }
            ro = [
                hit_p[0] + n[0] * 1e-4,
                hit_p[1] + n[1] * 1e-4,
                hit_p[2] + n[2] * 1e-4,
            ];
            rd = next_d;
        }
        for c in 0..3 {
            sum[c] += rad[c];
        }
    }
    sum.map(|v| v / spp as f64)
}

#[test]
fn cornell_box_ior_1_5_ggx_diffuse_matches_cpu_f64_reference() {
    let Some((device, queue, info, _)) = require_rt_gpu() else {
        return;
    };
    let (mut scene, cpu_tris) = build_cornell_box();
    // Switch all non-emissive Cornell materials to ior=1.5, roughness=1.0 (the exact code path
    // forced by ReferencePtScene::from_snapshot on real scenes).
    for mat in &mut scene.materials {
        if mat.emissive == [0.0; 3] {
            mat.ior = 1.5;
            mat.roughness = 1.0;
            mat.metallic = 0.0;
        }
    }
    let cfg = ReferencePtConfig {
        width: 128,
        height: 128,
        spp: 1024,
        samples_per_batch: 16,
        max_bounces: 12,
        seed: 202,
        tone_map: ToneMap::AcesFilmic,
        exposure: 1.0,
    };
    let out = render_reference_scene_on_device(&device, &queue, &info, &scene, &cfg)
        .expect("render cornell box ior 1.5");

    let kc = CpuKcRow::build(1.0);
    let (vp, _) = scene.camera.view_proj(1.0);
    let proj_uv = |wx: f32, wy: f32, wz: f32| -> (f64, f64) {
        let s = 1.0_f32 / 555.0;
        let clip = vp * glam::Vec4::new(wx * s, wy * s, wz * s, 1.0);
        let ndc = clip.truncate() / clip.w;
        ((ndc.x as f64) * 0.5 + 0.5, 0.5 - (ndc.y as f64) * 0.5)
    };
    let probe_specs: &[(&str, (f64, f64))] = &[
        ("ceiling_emitter", proj_uv(278.0, 548.7, 279.5)),
        ("ceiling_indirect", proj_uv(110.0, 548.8, 280.0)),
        ("back_wall_upper", proj_uv(278.0, 380.0, 559.2)),
        ("floor_front", proj_uv(278.0, 0.0, 120.0)),
        ("red_left_wall", proj_uv(552.0, 274.0, 280.0)),
        ("green_right_wall", proj_uv(0.0, 274.0, 280.0)),
        ("tall_box_red_bleed", proj_uv(448.0, 180.0, 326.0)),
    ];
    let mut measured = Vec::new();
    for &(name, (u, v)) in probe_specs {
        let (gpu_rgb, se_rgb) = patch_mean_and_se(&out, u, v, 1);
        let cpu_rgb = cpu_ref_probe_ior15(&cpu_tris, &scene.camera, u, v, 65536, 12, &kc);
        println!(
            "Cornell ior=1.5   {:<20} ({u:.3},{v:.3}): GPU=[{:.3}, {:.3}, {:.3}] +/- [{:.4},{:.4},{:.4}]  CPU_f64=[{:.3}, {:.3}, {:.3}]",
            name,
            gpu_rgb[0], gpu_rgb[1], gpu_rgb[2],
            se_rgb[0], se_rgb[1], se_rgb[2],
            cpu_rgb[0], cpu_rgb[1], cpu_rgb[2]
        );
        measured.push((name, gpu_rgb, cpu_rgb, se_rgb));
    }
    check_cornell_probes("Cornell ior=1.5 GGX+diffuse", &measured)
        .expect("Cornell ior=1.5 GGX+diffuse probe mismatch");
}

fn build_flat_quad_y0(half_extent: f32) -> (Vec<Vertex>, Vec<u32>) {
    let s = half_extent;
    let verts = vec![
        Vertex {
            position: [-s, 0.0, s],
            normal: [0.0, 1.0, 0.0],
        },
        Vertex {
            position: [s, 0.0, s],
            normal: [0.0, 1.0, 0.0],
        },
        Vertex {
            position: [s, 0.0, -s],
            normal: [0.0, 1.0, 0.0],
        },
        Vertex {
            position: [-s, 0.0, -s],
            normal: [0.0, 1.0, 0.0],
        },
    ];
    (verts, vec![0, 1, 2, 0, 2, 3])
}

#[test]
fn point_light_ggx_diffuse_matches_cpu_analytic() {
    let Some((device, queue, info, _)) = require_rt_gpu() else {
        return;
    };
    let cam = Camera {
        eye: [0.0, 2.0, 2.0],
        target: [0.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 45.0,
        znear: 0.05,
        zfar: 50.0,
    };
    let light_pos = [1.2_f64, 2.4, 0.8];
    let light_col = [1.0_f64, 0.85, 0.65];
    let light_int = 18.0_f64;
    let light_rad = 12.0_f64;

    let cases: &[(&str, [f32; 3], f32, f32)] = &[
        ("dielectric_r0.35", [0.6, 0.4, 0.3], 0.0, 0.35),
        ("metal_gold_r0.35", [0.95, 0.76, 0.30], 1.0, 0.35),
    ];

    for &(label, albedo, metallic, roughness) in cases {
        let mut scene = ReferencePtScene::new(
            cam,
            ReferenceEnv::Uniform([0.0, 0.0, 0.0]),
            ReferenceBackground::Environment,
        );
        scene.materials.push(ReferenceMaterial {
            base_color: albedo,
            metallic,
            roughness,
            ior: 1.5,
            ..Default::default()
        });
        let (v, i) = build_flat_quad_y0(6.0);
        scene.push_mesh(&v, &i, &[], &[], Mat4::IDENTITY, 0);
        scene.point_lights.push(ReferencePointLight {
            position: [
                light_pos[0] as f32,
                light_pos[1] as f32,
                light_pos[2] as f32,
            ],
            radius: light_rad as f32,
            color: [
                light_col[0] as f32,
                light_col[1] as f32,
                light_col[2] as f32,
            ],
            intensity: light_int as f32,
            direction: [0.0, -1.0, 0.0],
            outer_cone_cos: -1.0,
        });

        let cfg = ReferencePtConfig {
            width: 65,
            height: 65,
            spp: 64,
            samples_per_batch: 16,
            max_bounces: 2,
            seed: 11,
            tone_map: ToneMap::AcesFilmic,
            exposure: 1.0,
        };
        let out = render_reference_scene_on_device(&device, &queue, &info, &scene, &cfg)
            .expect("render point light GGX");
        // Pixel (32, 32) on 65x65 is centered at exact UV (32.5/65, 32.5/65) = (0.5, 0.5) -> [0,0,0]
        let (gpu_rgb, _) = patch_mean_and_se(&out, 0.5, 0.5, 0);

        // Exact closed-form analytic evaluation at origin [0, 0, 0]
        let kc = CpuKcRow::build(roughness as f64);
        let n = [0.0, 1.0, 0.0];
        let view = cpu_norm([cam.eye[0] as f64, cam.eye[1] as f64, cam.eye[2] as f64]);
        let dist_sq =
            light_pos[0] * light_pos[0] + light_pos[1] * light_pos[1] + light_pos[2] * light_pos[2];
        let dist = dist_sq.sqrt();
        let l_dir = [
            light_pos[0] / dist,
            light_pos[1] / dist,
            light_pos[2] / dist,
        ];
        let nol = cpu_dot(n, l_dir);
        let ratio = dist / light_rad;
        let win = (1.0 - ratio * ratio * ratio * ratio).max(0.0);
        let atten = (win * win) / dist_sq.max(0.001);
        let bsdf = cpu_eval_ggx_kc_bsdf(
            n,
            view,
            l_dir,
            [albedo[0] as f64, albedo[1] as f64, albedo[2] as f64],
            metallic as f64,
            1.5,
            &kc,
        );
        let cpu_rgb = [
            bsdf[0] * nol * light_col[0] * light_int * atten,
            bsdf[1] * nol * light_col[1] * light_int * atten,
            bsdf[2] * nol * light_col[2] * light_int * atten,
        ];
        println!(
            "PointLight GGX {label:<18}: GPU=[{:.5}, {:.5}, {:.5}]  CPU_analytic=[{:.5}, {:.5}, {:.5}]",
            gpu_rgb[0], gpu_rgb[1], gpu_rgb[2], cpu_rgb[0], cpu_rgb[1], cpu_rgb[2]
        );
        for c in 0..3 {
            let rel = (gpu_rgb[c] - cpu_rgb[c]).abs() / cpu_rgb[c].max(1.0e-4);
            assert!(
                rel < 0.025,
                "PointLight GGX {label} ch={c} mismatch: GPU={:.5} CPU={:.5} (rel={:.4})",
                gpu_rgb[c],
                cpu_rgb[c],
                rel
            );
        }
    }
}

#[test]
fn emissive_triangle_ggx_diffuse_matches_cpu_f64() {
    let Some((device, queue, info, _)) = require_rt_gpu() else {
        return;
    };
    let cam = Camera {
        eye: [0.0, 2.0, 2.0],
        target: [0.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 45.0,
        znear: 0.05,
        zfar: 50.0,
    };
    let albedo = [0.65_f32, 0.45, 0.30];
    let roughness = 0.4_f32;
    let em_rad = [12.0_f32, 8.0, 3.0];

    let mut scene = ReferencePtScene::new(
        cam,
        ReferenceEnv::Uniform([0.0, 0.0, 0.0]),
        ReferenceBackground::Environment,
    );
    scene.materials.push(ReferenceMaterial {
        base_color: albedo,
        metallic: 0.0,
        roughness,
        ior: 1.5,
        ..Default::default()
    });
    scene
        .materials
        .push(ReferenceMaterial::emissive(em_rad, false));

    let (qv, qi) = build_flat_quad_y0(6.0);
    scene.push_mesh(&qv, &qi, &[], &[], Mat4::IDENTITY, 0);

    // Overhead downward-facing emissive square [x: -0.5..0.5, y: 2.0, z: -0.5..0.5]
    let em_verts = vec![
        Vertex {
            position: [-0.5, 2.0, -0.5],
            normal: [0.0, -1.0, 0.0],
        },
        Vertex {
            position: [0.5, 2.0, -0.5],
            normal: [0.0, -1.0, 0.0],
        },
        Vertex {
            position: [0.5, 2.0, 0.5],
            normal: [0.0, -1.0, 0.0],
        },
        Vertex {
            position: [-0.5, 2.0, 0.5],
            normal: [0.0, -1.0, 0.0],
        },
    ];
    scene.push_mesh(&em_verts, &[0, 1, 2, 0, 2, 3], &[], &[], Mat4::IDENTITY, 1);

    let cfg = ReferencePtConfig {
        width: 64,
        height: 64,
        spp: 512,
        samples_per_batch: 16,
        max_bounces: 2,
        seed: 33,
        tone_map: ToneMap::AcesFilmic,
        exposure: 1.0,
    };
    let out = render_reference_scene_on_device(&device, &queue, &info, &scene, &cfg)
        .expect("render emissive tri GGX");
    let (gpu_rgb, _) = patch_mean_and_se(&out, 0.5, 0.5, 1);

    // Independent CPU f64 area integration over [-0.5, 0.5]^2 at y = 2.0
    let kc = CpuKcRow::build(roughness as f64);
    let n = [0.0, 1.0, 0.0];
    let view = cpu_norm([cam.eye[0] as f64, cam.eye[1] as f64, cam.eye[2] as f64]);
    let grid = 32usize;
    let d_area = 1.0 / (grid * grid) as f64;
    let mut cpu_rgb = [0.0_f64; 3];
    for iy in 0..grid {
        let lz = -0.5 + (iy as f64 + 0.5) / grid as f64;
        for ix in 0..grid {
            let lx = -0.5 + (ix as f64 + 0.5) / grid as f64;
            let to_l = [lx, 2.0, lz];
            let d2 = to_l[0] * to_l[0] + to_l[1] * to_l[1] + to_l[2] * to_l[2];
            let d = d2.sqrt();
            let l_dir = [to_l[0] / d, to_l[1] / d, to_l[2] / d];
            let nol = l_dir[1];
            let cos_l = l_dir[1]; // light normal = [0, -1, 0], -l_dir.y = l_dir[1]
            let bsdf = cpu_eval_ggx_kc_bsdf(
                n,
                view,
                l_dir,
                [albedo[0] as f64, albedo[1] as f64, albedo[2] as f64],
                0.0,
                1.5,
                &kc,
            );
            let geom = (nol * cos_l / d2) * d_area;
            for c in 0..3 {
                cpu_rgb[c] += bsdf[c] * em_rad[c] as f64 * geom;
            }
        }
    }
    println!(
        "EmissiveTri GGX r=0.4: GPU=[{:.5}, {:.5}, {:.5}]  CPU_f64=[{:.5}, {:.5}, {:.5}]",
        gpu_rgb[0], gpu_rgb[1], gpu_rgb[2], cpu_rgb[0], cpu_rgb[1], cpu_rgb[2]
    );
    for c in 0..3 {
        let rel = (gpu_rgb[c] - cpu_rgb[c]).abs() / cpu_rgb[c].max(1.0e-4);
        assert!(
            rel < 0.035,
            "EmissiveTri GGX ch={c} mismatch: GPU={:.5} CPU={:.5} (rel={:.4})",
            gpu_rgb[c],
            cpu_rgb[c],
            rel
        );
    }
}

fn cpu_eval_pano_bilinear(
    pano: &[[f32; 3]],
    pw: u32,
    ph: u32,
    yaw_deg: f64,
    dir: [f64; 3],
) -> [f64; 3] {
    let rad = yaw_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let p = [c * dir[0] - s * dir[2], dir[1], s * dir[0] + c * dir[2]];
    let az = if p[0].abs() + p[2].abs() > 1.0e-6 {
        p[2].atan2(p[0])
    } else {
        0.0
    };
    let u = (0.5 + az / (2.0 * std::f64::consts::PI)).rem_euclid(1.0);
    let v =
        (0.5 - p[1].clamp(-1.0, 1.0).asin() * std::f64::consts::FRAC_1_PI).clamp(0.0, 0.999_999);
    let fx = u * pw as f64 - 0.5;
    let fy = v * ph as f64 - 0.5;
    let x0 = fx.floor() as i32;
    let y0 = (fy.floor() as i32).clamp(0, ph as i32 - 1);
    let x1 = x0 + 1;
    let y1 = (y0 + 1).clamp(0, ph as i32 - 1);
    let tx = fx - x0 as f64;
    let ty = (fy - y0 as f64).clamp(0.0, 1.0);
    let wx0 = x0.rem_euclid(pw as i32) as u32;
    let wx1 = x1.rem_euclid(pw as i32) as u32;
    let c00 = pano[(y0 as u32 * pw + wx0) as usize];
    let c10 = pano[(y0 as u32 * pw + wx1) as usize];
    let c01 = pano[(y1 as u32 * pw + wx0) as usize];
    let c11 = pano[(y1 as u32 * pw + wx1) as usize];
    let mut out = [0.0_f64; 3];
    for ch in 0..3 {
        let top = c00[ch] as f64 * (1.0 - tx) + c10[ch] as f64 * tx;
        let bot = c01[ch] as f64 * (1.0 - tx) + c11[ch] as f64 * tx;
        out[ch] = top * (1.0 - ty) + bot * ty;
    }
    out
}

#[test]
fn non_uniform_panorama_mis_matches_bsdf_only() {
    let Some((device, queue, info, _)) = require_rt_gpu() else {
        return;
    };
    let pw = 64u32;
    let ph = 32u32;
    let yaw_deg = 35.0_f32;
    let mut pano = vec![[0.2_f32, 0.3, 0.5]; (pw * ph) as usize];
    // Localized bright softbox patch in one quadrant of the upper hemisphere
    for y in 4..12 {
        for x in 36..48 {
            pano[(y * pw + x) as usize] = [40.0, 25.0, 10.0];
        }
    }

    let albedo = [0.8_f32, 0.75, 0.70];
    let roughness = 0.6_f32;
    let cam = Camera {
        eye: [0.0, 0.0, 3.0],
        target: [0.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 45.0,
        znear: 0.05,
        zfar: 100.0,
    };
    let mut scene = ReferencePtScene::new(
        cam,
        ReferenceEnv::Panorama {
            width: pw,
            height: ph,
            rgb: pano.clone(),
            intensity: 1.0,
            yaw_deg,
        },
        ReferenceBackground::Environment,
    );
    scene.materials.push(ReferenceMaterial {
        base_color: albedo,
        metallic: 0.0,
        roughness,
        ior: 1.5,
        ..Default::default()
    });
    let (verts, idxs) = build_uv_sphere(1.0, 48, 64);
    scene.push_mesh(&verts, &idxs, &[], &[], Mat4::IDENTITY, 0);

    let cfg = ReferencePtConfig {
        width: 128,
        height: 128,
        spp: 1024,
        samples_per_batch: 16,
        max_bounces: 2,
        seed: 55,
        tone_map: ToneMap::AcesFilmic,
        exposure: 1.0,
    };
    let out = render_reference_scene_on_device(&device, &queue, &info, &scene, &cfg)
        .expect("render non-uniform pano");

    // Compare 5 distinct pixel centers on the sphere against pure CPU f64 BSDF-only sampling
    let kc = CpuKcRow::build(roughness as f64);
    let (vp, _) = cam.view_proj(1.0);
    let inv_vp = vp.inverse();
    let probes: &[(&str, u32, u32)] = &[
        ("center", 64, 64),
        ("left", 38, 64),
        ("right", 90, 64),
        ("top", 64, 38),
        ("bottom", 64, 90),
    ];

    for &(name, px, py) in probes {
        let u = (px as f64 + 0.5) / 128.0;
        let v = (py as f64 + 0.5) / 128.0;
        let p = out.linear_rgba32f[(py * 128 + px) as usize];
        let gpu_rgb = [p[0] as f64, p[1] as f64, p[2] as f64];
        // Ray-sphere intersection for unit sphere at origin
        let ndc = glam::Vec4::new(
            (u * 2.0 - 1.0) as f32,
            ((1.0 - v) * 2.0 - 1.0) as f32,
            1.0,
            1.0,
        );
        let wp = inv_vp * ndc;
        let ro = [0.0_f64, 0.0, 3.0];
        let rd = cpu_norm([
            (wp.x / wp.w) as f64 - ro[0],
            (wp.y / wp.w) as f64 - ro[1],
            (wp.z / wp.w) as f64 - ro[2],
        ]);
        let b = cpu_dot(ro, rd);
        let c_term = cpu_dot(ro, ro) - 1.0;
        let t = -b - (b * b - c_term).max(0.0).sqrt();
        let n = cpu_norm([ro[0] + rd[0] * t, ro[1] + rd[1] * t, ro[2] + rd[2] * t]);
        let view = [-rd[0], -rd[1], -rd[2]];

        // Pure BSDF-only stratified cosine hemisphere integration (no panorama CDF/NEE)
        let up = if n[1].abs() > 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let tx = cpu_norm(cpu_cross(up, n));
        let bx = cpu_cross(n, tx);
        let n_u1 = 64usize;
        let n_u2 = 128usize;
        let mut cpu_rgb = [0.0_f64; 3];
        for i1 in 0..n_u1 {
            let u1 = (i1 as f64 + 0.5) / n_u1 as f64;
            let r = u1.sqrt();
            let lz = (1.0 - u1).max(0.0).sqrt();
            for i2 in 0..n_u2 {
                let u2 = (i2 as f64 + 0.5) / n_u2 as f64;
                let phi = 2.0 * std::f64::consts::PI * u2;
                let l_dir = cpu_norm([
                    tx[0] * (r * phi.cos()) + bx[0] * (r * phi.sin()) + n[0] * lz,
                    tx[1] * (r * phi.cos()) + bx[1] * (r * phi.sin()) + n[1] * lz,
                    tx[2] * (r * phi.cos()) + bx[2] * (r * phi.sin()) + n[2] * lz,
                ]);
                let nol = cpu_dot(n, l_dir);
                if nol <= 1.0e-5 {
                    continue;
                }
                let env_l = cpu_eval_pano_bilinear(&pano, pw, ph, yaw_deg as f64, l_dir);
                let f = cpu_eval_ggx_kc_bsdf(
                    n,
                    view,
                    l_dir,
                    [albedo[0] as f64, albedo[1] as f64, albedo[2] as f64],
                    0.0,
                    1.5,
                    &kc,
                );
                let pdf = nol * std::f64::consts::FRAC_1_PI;
                for ch in 0..3 {
                    cpu_rgb[ch] += (f[ch] * nol * env_l[ch]) / pdf;
                }
            }
        }
        let inv_n = 1.0 / (n_u1 * n_u2) as f64;
        for v in &mut cpu_rgb {
            *v *= inv_n;
        }
        println!(
            "NonUniformPano MIS {name:<8}: GPU_MIS=[{:.4}, {:.4}, {:.4}]  CPU_BSDF_only=[{:.4}, {:.4}, {:.4}]",
            gpu_rgb[0], gpu_rgb[1], gpu_rgb[2], cpu_rgb[0], cpu_rgb[1], cpu_rgb[2]
        );
        for ch in 0..3 {
            let rel = (gpu_rgb[ch] - cpu_rgb[ch]).abs() / cpu_rgb[ch].max(0.05);
            assert!(
                rel < 0.04,
                "NonUniformPano MIS {name} ch={ch} mismatch: GPU={:.4} CPU_BSDF={:.4} (rel={:.4})",
                gpu_rgb[ch],
                cpu_rgb[ch],
                rel
            );
        }
    }
}

#[test]
fn bounce_cap_8_vs_16_bias_measured() {
    let Some((device, queue, info, _)) = require_rt_gpu() else {
        return;
    };
    let (scene, _) = build_cornell_box();
    let cfg8 = ReferencePtConfig {
        width: 96,
        height: 96,
        spp: 256,
        samples_per_batch: 16,
        max_bounces: 8,
        seed: 77,
        tone_map: ToneMap::AcesFilmic,
        exposure: 1.0,
    };
    let cfg16 = ReferencePtConfig {
        max_bounces: 16,
        ..cfg8
    };
    let out8 = render_reference_scene_on_device(&device, &queue, &info, &scene, &cfg8)
        .expect("cornell max_bounces=8");
    let out16 = render_reference_scene_on_device(&device, &queue, &info, &scene, &cfg16)
        .expect("cornell max_bounces=16");
    let mut sum8 = 0.0_f64;
    let mut sum16 = 0.0_f64;
    let mut count = 0usize;
    for (p8, p16) in out8.linear_rgba32f.iter().zip(&out16.linear_rgba32f) {
        let l8 = 0.2126 * p8[0] as f64 + 0.7152 * p8[1] as f64 + 0.0722 * p8[2] as f64;
        let l16 = 0.2126 * p16[0] as f64 + 0.7152 * p16[1] as f64 + 0.0722 * p16[2] as f64;
        if l16 < 5.0 {
            sum8 += l8;
            sum16 += l16;
            count += 1;
        }
    }
    let mean8 = sum8 / count.max(1) as f64;
    let mean16 = sum16 / count.max(1) as f64;
    let rel_bias = (mean8 - mean16) / mean16.max(1.0e-6);
    println!(
        "Cornell Box bounce-cap bias (max_bounces=8 vs 16, non-emitter mean luma): b8={mean8:.5} b16={mean16:.5} rel_diff={:.3}%",
        rel_bias * 100.0
    );
    assert!(
        rel_bias.abs() < 0.02,
        "bounce cap 8 vs 16 bias unexpectedly large: {:.3}%",
        rel_bias * 100.0
    );
}

// ============================================================================
// Minimal Radiance RGBE (.hdr) decoder + Three-Way Attribution Tests (Lead Item 3)
// ============================================================================

fn decode_radiance_hdr(bytes: &[u8]) -> Result<(u32, u32, Vec<[f32; 3]>), String> {
    let mut pos = 0usize;
    // Skip header lines until empty line
    while pos < bytes.len() {
        let start = pos;
        while pos < bytes.len() && bytes[pos] != b'\n' {
            pos += 1;
        }
        let line_end = if pos > start && bytes[pos - 1] == b'\r' {
            pos - 1
        } else {
            pos
        };
        let line = &bytes[start..line_end];
        if pos < bytes.len() {
            pos += 1;
        }
        if line.is_empty() {
            break;
        }
    }
    // Parse resolution line: "-Y <h> +X <w>"
    let res_start = pos;
    while pos < bytes.len() && bytes[pos] != b'\n' {
        pos += 1;
    }
    let res_str = std::str::from_utf8(&bytes[res_start..pos])
        .map_err(|e| e.to_string())?
        .trim();
    if pos < bytes.len() {
        pos += 1;
    }
    let parts: Vec<&str> = res_str.split_whitespace().collect();
    if parts.len() != 4 || parts[0] != "-Y" || parts[2] != "+X" {
        return Err(format!("unexpected HDR resolution header: {res_str}"));
    }
    let height: u32 = parts[1].parse().map_err(|e| format!("{e}"))?;
    let width: u32 = parts[3].parse().map_err(|e| format!("{e}"))?;
    let w = width as usize;
    let h = height as usize;
    let mut out = vec![[0.0_f32; 3]; w * h];
    let mut scanline = vec![0u8; w * 4];

    for y in 0..h {
        if pos + 4 > bytes.len() {
            return Err("truncated HDR scanline".into());
        }
        if bytes[pos] == 2 && bytes[pos + 1] == 2 && (bytes[pos + 2] & 0x80) == 0 {
            let sl_w = ((bytes[pos + 2] as usize) << 8) | (bytes[pos + 3] as usize);
            if sl_w != w {
                return Err(format!("HDR scanline width mismatch: {sl_w} != {w}"));
            }
            pos += 4;
            for ch in 0..4 {
                let mut x = 0usize;
                while x < w {
                    let code = bytes[pos];
                    pos += 1;
                    if code > 128 {
                        let run = (code - 128) as usize;
                        let val = bytes[pos];
                        pos += 1;
                        for _ in 0..run {
                            scanline[x * 4 + ch] = val;
                            x += 1;
                        }
                    } else {
                        let run = code as usize;
                        for _ in 0..run {
                            scanline[x * 4 + ch] = bytes[pos];
                            pos += 1;
                            x += 1;
                        }
                    }
                }
            }
        } else {
            for x in 0..w {
                scanline[x * 4..x * 4 + 4].copy_from_slice(&bytes[pos..pos + 4]);
                pos += 4;
            }
        }
        for x in 0..w {
            let r = scanline[x * 4];
            let g = scanline[x * 4 + 1];
            let b = scanline[x * 4 + 2];
            let e = scanline[x * 4 + 3];
            if e > 0 {
                let f = (2.0_f32).powi(e as i32 - 128 - 8);
                out[y * w + x] = [
                    (r as f32 + 0.5) * f,
                    (g as f32 + 0.5) * f,
                    (b as f32 + 0.5) * f,
                ];
            }
        }
    }
    Ok((width, height, out))
}

#[test]
fn single_surface_studio_hdri_three_way_audit() {
    let Some((device, queue, info, backend)) = require_rt_gpu() else {
        return;
    };
    let hdr_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../public/scenes/photoreal-studio/studio_small_08_2k.hdr");
    let hdr_bytes = std::fs::read(&hdr_path).expect("read studio_small_08_2k.hdr");
    let (pw, ph, pano) = decode_radiance_hdr(&hdr_bytes).expect("decode studio_small_08_2k.hdr");

    let cam = Camera {
        eye: [0.0, 2.0, 2.0],
        target: [0.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 45.0,
        znear: 0.05,
        zfar: 100.0,
    };
    let albedo = [0.5_f32, 0.5, 0.5];
    let roughness = 1.0_f32;
    let (qv, qi) = build_flat_quad_y0(20.0);

    // 1. Independent CPU f64 hemisphere integration of studio_small_08_2k.hdr on horizontal quad
    let kc = CpuKcRow::build(roughness as f64);
    let n = [0.0, 1.0, 0.0];
    let view = cpu_norm([cam.eye[0] as f64, cam.eye[1] as f64, cam.eye[2] as f64]);
    let mut cpu_rgb = [0.0_f64; 3];
    let dtheta = std::f64::consts::PI / ph as f64;
    let dphi = 2.0 * std::f64::consts::PI / pw as f64;
    for y in 0..ph {
        let v = (y as f64 + 0.5) / ph as f64;
        let el = (0.5 - v) * std::f64::consts::PI;
        if el <= 0.0 {
            continue;
        }
        let cos_el = el.cos();
        let sin_el = el.sin();
        let domega = cos_el * dtheta * dphi;
        for x in 0..pw {
            let u = (x as f64 + 0.5) / pw as f64;
            let az = (u - 0.5) * 2.0 * std::f64::consts::PI;
            let l_dir = [cos_el * az.cos(), sin_el, cos_el * az.sin()];
            let env_l = pano[(y * pw + x) as usize];
            let f = cpu_eval_ggx_kc_bsdf(
                n,
                view,
                l_dir,
                [albedo[0] as f64, albedo[1] as f64, albedo[2] as f64],
                0.0,
                1.5,
                &kc,
            );
            for ch in 0..3 {
                cpu_rgb[ch] += f[ch] * sin_el * env_l[ch] as f64 * domega;
            }
        }
    }

    // 2. GPU OfflineReferencePathTracer
    let mut ref_scene = ReferencePtScene::new(
        cam,
        ReferenceEnv::Panorama {
            width: pw,
            height: ph,
            rgb: pano.clone(),
            intensity: 1.0,
            yaw_deg: 0.0,
        },
        ReferenceBackground::Environment,
    );
    ref_scene.materials.push(ReferenceMaterial {
        base_color: albedo,
        metallic: 0.0,
        roughness,
        ior: 1.5,
        ..Default::default()
    });
    ref_scene.push_mesh(&qv, &qi, &[], &[], Mat4::IDENTITY, 0);
    let ref_out = render_reference_scene_on_device(
        &device,
        &queue,
        &info,
        &ref_scene,
        &ReferencePtConfig {
            width: 64,
            height: 64,
            spp: 512,
            samples_per_batch: 16,
            max_bounces: 2,
            seed: 91,
            tone_map: ToneMap::AcesFilmic,
            exposure: 1.0,
        },
    )
    .expect("render studio hdri single surface ref");
    let (gpu_ref_rgb, _) = patch_mean_and_se(&ref_out, 0.5, 0.5, 2);

    // 3. Real-time bindless Renderer (exact path used by UnifiedBridge / photoreal_studio)
    let instance = wgpu::Instance::new(aether_render::preferred_instance_descriptor(backend));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .expect("request adapter");
    let mut renderer = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
        64, 64, &adapter, true,
    ))
    .expect("open renderer");
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    renderer.set_tone_map(ToneMap::AcesFilmic);
    renderer.set_exposure(1.0).unwrap();
    renderer
        .set_hdr_environment(Some(HdrEnvironment {
            width: pw,
            height: ph,
            rgb: &pano,
        }))
        .expect("set studio hdr");
    renderer.set_ibl_intensity(1.0);
    renderer.set_light(Light {
        intensity: 0.0,
        ..Light::default()
    });
    let snap = RenderSceneSnapshot {
        camera: Some(cam.into()),
        directional_light: Some(Light {
            intensity: 0.0,
            ..Light::default()
        }),
        meshes: vec![RenderMeshAsset {
            handle: RenderMeshHandle(1),
            vertices: qv,
            indices: qi,
            texcoords: Vec::new(),
            tangents: Vec::new(),
            emission: [0.0; 3],
            generation: 1,
        }],
        materials: vec![RenderMaterialDesc {
            handle: RenderMaterialHandle(1),
            base_color_factor: [albedo[0], albedo[1], albedo[2], 1.0],
            metallic: 0.0,
            roughness,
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
        .try_sync_scene_snapshot(&snap)
        .expect("sync studio quad");
    for _ in 0..8 {
        let _ = renderer.frame_stats();
    }
    let hdr_bytes_rt = pollster::block_on(renderer.capture_hdr_rgba16f()).expect("capture rt hdr");
    let rt_px: &[[u16; 4]] = bytemuck::cast_slice(&hdr_bytes_rt);
    let rt_center = rt_px[32 * 64 + 32];
    let rt_rgb = [
        half::f16::from_bits(rt_center[0]).to_f32() as f64,
        half::f16::from_bits(rt_center[1]).to_f32() as f64,
        half::f16::from_bits(rt_center[2]).to_f32() as f64,
    ];
    let cpu_luma = 0.2126 * cpu_rgb[0] + 0.7152 * cpu_rgb[1] + 0.0722 * cpu_rgb[2];
    let ref_luma = 0.2126 * gpu_ref_rgb[0] + 0.7152 * gpu_ref_rgb[1] + 0.0722 * gpu_ref_rgb[2];
    let rt_luma = 0.2126 * rt_rgb[0] + 0.7152 * rt_rgb[1] + 0.0722 * rt_rgb[2];
    println!(
        "Studio HDRI 3-way (single floor): CPU_f64=[{:.4},{:.4},{:.4}] RefPT=[{:.4},{:.4},{:.4}] (ratio={:.4}) RT_bindless=[{:.4},{:.4},{:.4}] (ratio={:.4})",
        cpu_rgb[0], cpu_rgb[1], cpu_rgb[2],
        gpu_ref_rgb[0], gpu_ref_rgb[1], gpu_ref_rgb[2],
        ref_luma / cpu_luma,
        rt_rgb[0], rt_rgb[1], rt_rgb[2],
        rt_luma / cpu_luma
    );
    // Assert OfflineReferencePathTracer matches independent CPU f64 within 3%
    for ch in 0..3 {
        let rel = (gpu_ref_rgb[ch] - cpu_rgb[ch]).abs() / cpu_rgb[ch].max(1.0e-4);
        assert!(
            rel < 0.03,
            "Studio HDRI RefPT vs CPU_f64 ch={ch} mismatch: RefPT={:.4} CPU={:.4} (rel={:.4})",
            gpu_ref_rgb[ch],
            cpu_rgb[ch],
            rel
        );
    }
}

#[test]
fn single_surface_occluded_corridor_three_way_audit() {
    let Some((device, queue, info, backend)) = require_rt_gpu() else {
        return;
    };
    let cam = Camera {
        eye: [0.0, 1.5, 3.0],
        target: [0.0, 1.5, 0.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 45.0,
        znear: 0.05,
        zfar: 100.0,
    };
    let sky = [0.35_f32, 0.55, 0.95];
    let ground = [0.18_f32, 0.14, 0.10];
    let ibl_int = 0.95_f32;
    let albedo = [0.5_f32, 0.5, 0.5];
    let pl_pos = [3.0_f32, 1.5, 1.2];
    let pl_col = [1.0_f32, 0.56, 0.20];
    let pl_int = 12.0_f32;
    let pl_rad = 8.5_f32;

    // Vertical wall at z=0 facing +Z, plus roof at y=3.2 and baffle at x=1.5 blocking point light at x=3.0
    let wall_v = vec![
        Vertex {
            position: [-4.0, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
        },
        Vertex {
            position: [4.0, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
        },
        Vertex {
            position: [4.0, 4.0, 0.0],
            normal: [0.0, 0.0, 1.0],
        },
        Vertex {
            position: [-4.0, 4.0, 0.0],
            normal: [0.0, 0.0, 1.0],
        },
    ];
    let wall_i = vec![0u32, 1, 2, 0, 2, 3];
    let roof_v = vec![
        Vertex {
            position: [-5.0, 3.2, -1.0],
            normal: [0.0, -1.0, 0.0],
        },
        Vertex {
            position: [5.0, 3.2, -1.0],
            normal: [0.0, -1.0, 0.0],
        },
        Vertex {
            position: [5.0, 3.2, 6.0],
            normal: [0.0, -1.0, 0.0],
        },
        Vertex {
            position: [-5.0, 3.2, 6.0],
            normal: [0.0, -1.0, 0.0],
        },
    ];
    let baffle_v = vec![
        Vertex {
            position: [1.5, 0.0, 0.0],
            normal: [-1.0, 0.0, 0.0],
        },
        Vertex {
            position: [1.5, 0.0, 3.0],
            normal: [-1.0, 0.0, 0.0],
        },
        Vertex {
            position: [1.5, 3.2, 3.0],
            normal: [-1.0, 0.0, 0.0],
        },
        Vertex {
            position: [1.5, 3.2, 0.0],
            normal: [-1.0, 0.0, 0.0],
        },
    ];
    let mut occ_v = roof_v;
    let base = occ_v.len() as u32;
    occ_v.extend(baffle_v);
    let occ_i = vec![
        0,
        1,
        2,
        0,
        2,
        3,
        base,
        base + 1,
        base + 2,
        base,
        base + 2,
        base + 3,
    ];

    let mut ref_scene = ReferencePtScene::new(
        cam,
        ReferenceEnv::SkyGradient {
            sky,
            ground,
            intensity: ibl_int,
        },
        ReferenceBackground::Environment,
    );
    ref_scene.materials.push(ReferenceMaterial {
        base_color: albedo,
        metallic: 0.0,
        roughness: 1.0,
        ior: 1.5,
        double_sided: true,
        ..Default::default()
    });
    ref_scene.push_mesh(&wall_v, &wall_i, &[], &[], Mat4::IDENTITY, 0);
    ref_scene.push_mesh(&occ_v, &occ_i, &[], &[], Mat4::IDENTITY, 0);
    ref_scene.point_lights.push(ReferencePointLight {
        position: pl_pos,
        radius: pl_rad,
        color: pl_col,
        intensity: pl_int,
        direction: [0.0, -1.0, 0.0],
        outer_cone_cos: -1.0,
    });
    let ref_out = render_reference_scene_on_device(
        &device,
        &queue,
        &info,
        &ref_scene,
        &ReferencePtConfig {
            width: 64,
            height: 64,
            spp: 256,
            samples_per_batch: 16,
            max_bounces: 4,
            seed: 42,
            tone_map: ToneMap::AcesFilmic,
            exposure: 1.0,
        },
    )
    .expect("render occluded corridor ref");
    let (ref_rgb, _) = patch_mean_and_se(&ref_out, 0.5, 0.5, 1);

    let instance = wgpu::Instance::new(aether_render::preferred_instance_descriptor(backend));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .expect("request adapter");
    let mut renderer = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
        64, 64, &adapter, true,
    ))
    .expect("open renderer");
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    renderer.set_tone_map(ToneMap::AcesFilmic);
    renderer.set_exposure(1.0).unwrap();
    renderer.set_ibl_intensity(ibl_int);
    renderer.set_light(Light {
        intensity: 0.0,
        ..Light::default()
    });
    let pl = PointLight::point(pl_pos, pl_col, pl_int, pl_rad, true);
    let snap = RenderSceneSnapshot {
        camera: Some(cam.into()),
        directional_light: Some(Light {
            intensity: 0.0,
            ..Light::default()
        }),
        point_lights: vec![pl],
        meshes: vec![
            RenderMeshAsset {
                handle: RenderMeshHandle(1),
                vertices: wall_v,
                indices: wall_i,
                texcoords: Vec::new(),
                tangents: Vec::new(),
                emission: [0.0; 3],
                generation: 1,
            },
            RenderMeshAsset {
                handle: RenderMeshHandle(2),
                vertices: occ_v,
                indices: occ_i,
                texcoords: Vec::new(),
                tangents: Vec::new(),
                emission: [0.0; 3],
                generation: 1,
            },
        ],
        materials: vec![RenderMaterialDesc {
            handle: RenderMaterialHandle(1),
            base_color_factor: [albedo[0], albedo[1], albedo[2], 1.0],
            metallic: 0.0,
            roughness: 1.0,
            double_sided: true,
            ..Default::default()
        }],
        entities: vec![
            RenderEntityDesc {
                id: 1,
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                ..Default::default()
            },
            RenderEntityDesc {
                id: 2,
                mesh: RenderMeshHandle(2),
                material: RenderMaterialHandle(1),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    renderer
        .try_sync_scene_snapshot(&snap)
        .expect("sync corridor");

    let mut measure_rt = |rt_gi: bool, sky_samples: u32| -> [f64; 3] {
        let _ = renderer.set_ray_traced_gi(rt_gi);
        let _ = renderer.set_ray_traced_skylight_samples(sky_samples);
        renderer.reset_temporal_history();
        for _ in 0..8 {
            let _ = renderer.frame_stats();
        }
        let bytes = pollster::block_on(renderer.capture_hdr_rgba16f()).expect("capture hdr");
        let px: &[[u16; 4]] = bytemuck::cast_slice(&bytes);
        let c = px[32 * 64 + 32];
        [
            half::f16::from_bits(c[0]).to_f32() as f64,
            half::f16::from_bits(c[1]).to_f32() as f64,
            half::f16::from_bits(c[2]).to_f32() as f64,
        ]
    };
    let rt_shipped = measure_rt(false, 4);
    let rt_forced_gi = measure_rt(true, 2);
    let ref_luma = 0.2126 * ref_rgb[0] + 0.7152 * ref_rgb[1] + 0.0722 * ref_rgb[2];
    let ship_luma = 0.2126 * rt_shipped[0] + 0.7152 * rt_shipped[1] + 0.0722 * rt_shipped[2];
    let gi_luma = 0.2126 * rt_forced_gi[0] + 0.7152 * rt_forced_gi[1] + 0.0722 * rt_forced_gi[2];
    println!(
        "Occluded Corridor 3-way: RefPT=[{:.4},{:.4},{:.4}] (luma={ref_luma:.4})  RT_shipped(gi=false,sky=4)=[{:.4},{:.4},{:.4}] (ratio={:.2}x)  RT_forced(gi=true,sky=2)=[{:.4},{:.4},{:.4}] (ratio={:.2}x)",
        ref_rgb[0], ref_rgb[1], ref_rgb[2],
        rt_shipped[0], rt_shipped[1], rt_shipped[2], ship_luma / ref_luma.max(1e-5),
        rt_forced_gi[0], rt_forced_gi[1], rt_forced_gi[2], gi_luma / ref_luma.max(1e-5)
    );
    // In this occluded corridor (baffle blocks orange point light at x=3, roof blocks upper sky):
    // 1. RefPT receives cool bounced sky (B > R) because the baffle blocks the orange point light.
    // 2. RT_shipped(gi=false, sky=4) leaks the unshadowed orange point light through the baffle (R > B).
    // 3. RT_forced(gi=true, sky=2) additionally disables skylight_visibility in bindless.rs (>2x luma leak).
    assert!(
        ref_rgb[2] > ref_rgb[0],
        "expected occluded RefPT corridor to block orange point light (B > R): {ref_rgb:?}"
    );
    assert!(
        rt_shipped[0] > rt_shipped[2] * 1.5,
        "expected bindless RT to leak unshadowed orange point light through baffle (R > 1.5*B): {rt_shipped:?}"
    );
    assert!(
        gi_luma > ship_luma * 2.0,
        "expected rt_gi=true in bindless to leak >2x unoccluded sky IBL (gi={gi_luma:.4}, ship={ship_luma:.4})"
    );
}
