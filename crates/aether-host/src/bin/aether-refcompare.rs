//! Native Pillar A reference-compare capture binary (`aether-refcompare`).
//!
//! Renders a scene + camera through:
//! 1. Aether's real-time hardware-RT path after warm-up (plus frame-time telemetry);
//! 2. Real-time temporal stability sequences (static frames, then short camera move + settle);
//! 3. Unbiased `OfflineReferencePathTracer` (no denoiser, no temporal reuse, no clamping);
//! 4. Optional second independent reference seed to quantify Monte Carlo noise.

use aether_core::WeatherSystem;
use aether_host::app::write_rgba8_png;
use aether_host::asset_import::{import_asset, ChannelConvention, ImportOptions};
use aether_host::studio::StudioScene;
use aether_host::unified_bridge::{MaterialPresetInfo, UnifiedBridge};
use aether_render::{
    preferred_instance_descriptor, Camera, ClearColor, Light, PointLight, ReferenceBackground,
    ReferencePtConfig, RenderEntityDesc, RenderMaterialDesc, RenderMaterialHandle, RenderMeshAsset,
    RenderMeshHandle, RenderSceneSnapshot, Renderer, ToneMap, Vertex, VolumetricCloudsConfig,
};
use glam::{Mat4, Vec3};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::f32::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

struct CliArgs {
    scene: PathBuf,
    camera: Option<String>,
    eye: Option<[f32; 3]>,
    target: Option<[f32; 3]>,
    fov: Option<f32>,
    camera_path: Option<PathBuf>,
    width: u32,
    height: u32,
    warmup: u32,
    measure_frames: u32,
    static_frames: u32,
    move_frames: u32,
    settle_frames: u32,
    spp: u32,
    max_bounces: u32,
    seed: u32,
    second_ref_seed: Option<u32>,
    backend: wgpu::Backends,
    out_dir: PathBuf,
    asset_dir: Option<PathBuf>,
    skip_reference: bool,
    disable_rt_shadows: bool,
    rt_exposure_override: Option<f32>,
}

fn parse_vec3(s: &str) -> Result<[f32; 3], String> {
    let parts: Vec<f32> = s
        .split(',')
        .map(|p| {
            p.trim()
                .parse::<f32>()
                .map_err(|e| format!("bad float '{p}': {e}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if parts.len() != 3 {
        return Err(format!("expected X,Y,Z, got '{s}'"));
    }
    Ok([parts[0], parts[1], parts[2]])
}

fn parse_args() -> Result<CliArgs, String> {
    let mut scene = None;
    let mut camera = None;
    let mut eye = None;
    let mut target = None;
    let mut fov = None;
    let mut camera_path = None;
    let mut width = 1280u32;
    let mut height = 720u32;
    let mut warmup = 24u32;
    let mut measure_frames = 16u32;
    let mut static_frames = 12u32;
    let mut move_frames = 10u32;
    let mut settle_frames = 16u32;
    let mut spp = 256u32;
    let mut max_bounces = 8u32;
    let mut seed = 1u32;
    let mut second_ref_seed = None;
    let mut backend = wgpu::Backends::VULKAN;
    let mut out_dir = None;
    let mut asset_dir = None;
    let mut skip_reference = false;
    let mut disable_rt_shadows = false;
    let mut rt_exposure_override = None;

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let next =
            |flag: &str, it: &mut std::iter::Skip<std::env::Args>| -> Result<String, String> {
                it.next().ok_or_else(|| format!("{flag} requires a value"))
            };
        match arg.as_str() {
            "--scene" => scene = Some(PathBuf::from(next("--scene", &mut it)?)),
            "--camera" => camera = Some(next("--camera", &mut it)?),
            "--eye" => eye = Some(parse_vec3(&next("--eye", &mut it)?)?),
            "--target" => target = Some(parse_vec3(&next("--target", &mut it)?)?),
            "--fov" => {
                fov = Some(
                    next("--fov", &mut it)?
                        .parse()
                        .map_err(|e| format!("--fov: {e}"))?,
                )
            }
            "--camera-path" => camera_path = Some(PathBuf::from(next("--camera-path", &mut it)?)),
            "--width" => {
                width = next("--width", &mut it)?
                    .parse()
                    .map_err(|e| format!("--width: {e}"))?
            }
            "--height" => {
                height = next("--height", &mut it)?
                    .parse()
                    .map_err(|e| format!("--height: {e}"))?
            }
            "--warmup" => {
                warmup = next("--warmup", &mut it)?
                    .parse()
                    .map_err(|e| format!("--warmup: {e}"))?
            }
            "--measure-frames" => {
                measure_frames = next("--measure-frames", &mut it)?
                    .parse()
                    .map_err(|e| format!("--measure-frames: {e}"))?
            }
            "--static-frames" => {
                static_frames = next("--static-frames", &mut it)?
                    .parse()
                    .map_err(|e| format!("--static-frames: {e}"))?
            }
            "--move-frames" => {
                move_frames = next("--move-frames", &mut it)?
                    .parse()
                    .map_err(|e| format!("--move-frames: {e}"))?
            }
            "--settle-frames" => {
                settle_frames = next("--settle-frames", &mut it)?
                    .parse()
                    .map_err(|e| format!("--settle-frames: {e}"))?
            }
            "--spp" => {
                spp = next("--spp", &mut it)?
                    .parse()
                    .map_err(|e| format!("--spp: {e}"))?
            }
            "--max-bounces" => {
                max_bounces = next("--max-bounces", &mut it)?
                    .parse()
                    .map_err(|e| format!("--max-bounces: {e}"))?
            }
            "--seed" => {
                seed = next("--seed", &mut it)?
                    .parse()
                    .map_err(|e| format!("--seed: {e}"))?
            }
            "--second-ref-seed" => {
                second_ref_seed = Some(
                    next("--second-ref-seed", &mut it)?
                        .parse()
                        .map_err(|e| format!("--second-ref-seed: {e}"))?,
                )
            }
            "--backend" => {
                let b = next("--backend", &mut it)?;
                backend = match b.to_ascii_lowercase().as_str() {
                    "vulkan" | "vk" => wgpu::Backends::VULKAN,
                    "dx12" | "d3d12" => wgpu::Backends::DX12,
                    other => return Err(format!("unknown backend '{other}' (use vulkan or dx12)")),
                };
            }
            "--out-dir" => out_dir = Some(PathBuf::from(next("--out-dir", &mut it)?)),
            "--asset-dir" => asset_dir = Some(PathBuf::from(next("--asset-dir", &mut it)?)),
            "--skip-reference" => skip_reference = true,
            "--disable-rt-shadows" => disable_rt_shadows = true,
            "--rt-exposure-override" => {
                rt_exposure_override = Some(
                    next("--rt-exposure-override", &mut it)?
                        .parse()
                        .map_err(|e| format!("--rt-exposure-override: {e}"))?,
                );
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
    }

    Ok(CliArgs {
        scene: scene.ok_or("--scene is required")?,
        camera,
        eye,
        target,
        fov,
        camera_path,
        width: width.max(16),
        height: height.max(16),
        warmup,
        measure_frames: measure_frames.max(1),
        static_frames,
        move_frames,
        settle_frames,
        spp: spp.max(1),
        max_bounces: max_bounces.max(1),
        seed,
        second_ref_seed,
        backend,
        out_dir: out_dir.ok_or("--out-dir is required")?,
        asset_dir,
        skip_reference,
        disable_rt_shadows,
        rt_exposure_override,
    })
}

// ============================================================================
// Procedural geometry helpers for built-in Aether JSON scenes (arena, vault, agent_demo)
// ============================================================================

fn build_box_mesh(hx: f32, hy: f32, hz: f32) -> (Vec<Vertex>, Vec<u32>) {
    let faces: &[([f32; 3], [[f32; 3]; 4])] = &[
        (
            [0.0, 0.0, 1.0],
            [
                [-hx, 0.0, hz],
                [hx, 0.0, hz],
                [hx, hy * 2.0, hz],
                [-hx, hy * 2.0, hz],
            ],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [hx, 0.0, -hz],
                [-hx, 0.0, -hz],
                [-hx, hy * 2.0, -hz],
                [hx, hy * 2.0, -hz],
            ],
        ),
        (
            [1.0, 0.0, 0.0],
            [
                [hx, 0.0, hz],
                [hx, 0.0, -hz],
                [hx, hy * 2.0, -hz],
                [hx, hy * 2.0, hz],
            ],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [-hx, 0.0, -hz],
                [-hx, 0.0, hz],
                [-hx, hy * 2.0, hz],
                [-hx, hy * 2.0, -hz],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [
                [-hx, hy * 2.0, hz],
                [hx, hy * 2.0, hz],
                [hx, hy * 2.0, -hz],
                [-hx, hy * 2.0, -hz],
            ],
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [-hx, 0.0, -hz],
                [hx, 0.0, -hz],
                [hx, 0.0, hz],
                [-hx, 0.0, hz],
            ],
        ),
    ];
    let mut verts = Vec::with_capacity(24);
    let mut idxs = Vec::with_capacity(36);
    for &(n, pts) in faces {
        let base = verts.len() as u32;
        for pos in pts {
            verts.push(Vertex {
                position: pos,
                normal: n,
            });
        }
        idxs.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (verts, idxs)
}

fn build_sphere_mesh(
    radius: f32,
    y_center: f32,
    stacks: u32,
    slices: u32,
) -> (Vec<Vertex>, Vec<u32>) {
    let mut verts = Vec::new();
    let mut idxs = Vec::new();
    for i in 0..=stacks {
        let phi = (i as f32 / stacks as f32) * PI;
        let (sp, cp) = phi.sin_cos();
        for j in 0..=slices {
            let theta = (j as f32 / slices as f32) * 2.0 * PI;
            let (st, ct) = theta.sin_cos();
            let nx = sp * ct;
            let ny = cp;
            let nz = sp * st;
            verts.push(Vertex {
                position: [nx * radius, y_center + ny * radius, nz * radius],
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
                idxs.extend_from_slice(&[a, c, b]);
            }
            if i != stacks - 1 {
                idxs.extend_from_slice(&[c, d, b]);
            }
        }
    }
    (verts, idxs)
}

fn build_arch_mesh() -> (Vec<Vertex>, Vec<u32>) {
    let mut verts = Vec::new();
    let mut idxs = Vec::new();
    let mut add_box = |cx: f32, cy: f32, cz: f32, hx: f32, hy: f32, hz: f32| {
        let (bv, bi) = build_box_mesh(hx, hy, hz);
        let base = verts.len() as u32;
        for mut v in bv {
            v.position[0] += cx;
            v.position[1] += cy;
            v.position[2] += cz;
            verts.push(v);
        }
        idxs.extend(bi.into_iter().map(|i| i + base));
    };
    add_box(-1.6, 0.0, 0.0, 0.35, 1.8, 0.35);
    add_box(1.6, 0.0, 0.0, 0.35, 1.8, 0.35);
    add_box(0.0, 3.6, 0.0, 2.0, 0.35, 0.40);
    (verts, idxs)
}

fn build_prefab_mesh(kind: &str) -> (Vec<Vertex>, Vec<u32>) {
    match kind {
        "orb" => build_sphere_mesh(1.35, 1.6, 24, 32),
        "drone" => build_sphere_mesh(0.65, 0.65, 18, 24),
        "arch" => build_arch_mesh(),
        "tower" => build_box_mesh(0.95, 2.8, 0.95),
        "spire" => build_box_mesh(0.55, 3.4, 0.55),
        "monolith" => build_box_mesh(0.85, 2.4, 0.45),
        "crystal" => build_sphere_mesh(1.1, 1.4, 6, 8),
        "plane" => {
            let s = 40.0_f32;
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
        _ => build_box_mesh(0.8, 0.8, 0.8),
    }
}

fn prefab_material_desc(name: &str, handle: RenderMaterialHandle) -> RenderMaterialDesc {
    let mut m = RenderMaterialDesc {
        handle,
        ..Default::default()
    };
    match name {
        "gold_emit" => {
            m.base_color_factor = [0.95, 0.76, 0.30, 1.0];
            m.metallic = 0.95;
            m.roughness = 0.18;
            m.emissive_factor = [3.6, 2.4, 0.6];
        }
        "ember" => {
            m.base_color_factor = [0.85, 0.25, 0.10, 1.0];
            m.metallic = 0.2;
            m.roughness = 0.35;
            m.emissive_factor = [4.0, 1.1, 0.25];
        }
        "teal_glass" => {
            m.base_color_factor = [0.12, 0.78, 0.82, 1.0];
            m.metallic = 0.15;
            m.roughness = 0.08;
        }
        "ice" => {
            m.base_color_factor = [0.76, 0.88, 0.98, 1.0];
            m.metallic = 0.05;
            m.roughness = 0.12;
        }
        "metal_dark" => {
            m.base_color_factor = [0.22, 0.24, 0.28, 1.0];
            m.metallic = 0.92;
            m.roughness = 0.22;
        }
        "ceramic" => {
            m.base_color_factor = [0.88, 0.86, 0.82, 1.0];
            m.metallic = 0.0;
            m.roughness = 0.25;
        }
        "ground_glossy" => {
            m.base_color_factor = [0.14, 0.16, 0.20, 1.0];
            m.metallic = 0.25;
            m.roughness = 0.24;
        }
        _ => {
            m.base_color_factor = [0.65, 0.67, 0.72, 1.0];
            m.metallic = 0.1;
            m.roughness = 0.45;
        }
    }
    m
}

struct LoadedSceneContext {
    scene_name: String,
    camera: Camera,
    camera_name: String,
    background: ReferenceBackground,
    triangles: u32,
}

fn load_scene_into_renderer(
    args: &CliArgs,
    renderer: &mut Renderer,
) -> Result<LoadedSceneContext, String> {
    let scene_path = &args.scene;
    let ext = scene_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let file_stem = scene_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("scene")
        .to_string();

    let mut bridge = UnifiedBridge::new(BTreeMap::<String, MaterialPresetInfo>::new());
    let weather = WeatherSystem::default();

    // Preserve shipped renderer defaults (ssr=true, bounce_field=true, ray_traced_gi=false,
    // half_res_rt_gi=false, vignette=0.0) and match aether-host/src/app.rs:594-597 & 2543
    // (skylight_samples=4, reflections=1 when RT shadows are enabled; ToneMap::AcesFilmic).
    let mut atmo = renderer.atmosphere_config();
    atmo.enabled = false;
    renderer.set_atmosphere_config(atmo);
    renderer.set_tone_map(ToneMap::AcesFilmic);
    renderer.set_exposure(1.0).map_err(|e| format!("{e:?}"))?;

    if !args.disable_rt_shadows && renderer.has_hardware_ray_tracing() {
        let _ = renderer.set_ray_traced_skylight_samples(4);
        let _ = renderer.set_ray_traced_reflections(1);
    } else {
        let _ = renderer.set_ray_traced_gi(false);
        let _ = renderer.set_ray_traced_skylight_samples(0);
        let _ = renderer.set_ray_traced_reflections(0);
    }

    let (scene_name, mut camera, mut camera_name, background, triangles) = if file_stem
        == "photoreal_studio"
    {
        let asset_root = scene_path
            .parent()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("public"));
        let studio = StudioScene::load(&asset_root).map_err(|e| e.to_string())?;
        renderer.set_clear(studio.clear);
        let zero_light = Light {
            intensity: 0.0,
            ..Light::default()
        };
        renderer.set_light(zero_light);
        renderer
            .set_hdr_environment(Some(studio.hdr_environment()))
            .map_err(|e| format!("{e:?}"))?;
        renderer.set_ibl_intensity(studio.environment_intensity);
        renderer.set_point_lights(&[]);
        renderer.set_snapshot_default_ground(false);
        bridge.ingest_studio(&studio, renderer);

        let cam_req = args.camera.as_deref().unwrap_or("hero");
        let cam = match cam_req {
            "closeup" => Camera {
                eye: [-1.75, 1.85, 2.55],
                target: [0.0, 1.52, 0.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 38.0,
                znear: 0.05,
                zfar: 200.0,
            },
            _ => studio.camera,
        };
        let _stats = bridge
            .sync_to_renderer(renderer, Some(cam), zero_light, &[], &[], &weather)
            .map_err(|e| format!("{e:?}"))?;
        // Ensure studio scene has no default UnifiedScene sun light
        renderer.set_light(zero_light);
        renderer.set_point_lights(&[]);
        let bg = ReferenceBackground::SolidClear([
            studio.clear.r as f32,
            studio.clear.g as f32,
            studio.clear.b as f32,
        ]);
        (
            "photoreal_studio".to_string(),
            cam,
            cam_req.to_string(),
            bg,
            (studio.geometry.indices.len() / 3 + studio.floor.geometry.indices.len() / 3) as u32,
        )
    } else if file_stem.contains("sponza") || ext == "gltf" || ext == "glb" {
        let gltf_path = if ext == "gltf" || ext == "glb" {
            scene_path.clone()
        } else {
            args.asset_dir
                .clone()
                .unwrap_or_else(|| PathBuf::from("target/sponza-source"))
                .join("Sponza.gltf")
        };
        let imported = import_asset(
            &gltf_path,
            &ImportOptions {
                convention: ChannelConvention::Gltf,
                flip_normal_y: false,
                normalize_extent: None,
                scale: 1.0,
                max_texture_dim: 1024,
            },
        )?;
        let clear = ClearColor {
            r: 0.14,
            g: 0.20,
            b: 0.28,
            a: 1.0,
        };
        renderer.set_clear(clear);
        let sun = Light {
            direction: [-0.22, 0.94, 0.25],
            color: [1.0, 0.94, 0.84],
            intensity: 4.5,
        };
        renderer.set_light(sun);
        let _ = renderer.set_sun_angular_radius(2.5);
        let _ = renderer.set_hdr_environment(None);
        renderer.set_ibl_intensity(0.95);
        let cast_sh = !args.disable_rt_shadows && renderer.has_hardware_ray_tracing();
        let point_lights = vec![
            PointLight::point([-4.95, 1.75, -1.76], [1.0, 0.56, 0.20], 12.0, 8.5, cast_sh),
            PointLight::point([-4.95, 1.75, 1.15], [1.0, 0.56, 0.20], 12.0, 8.5, cast_sh),
            PointLight::point([3.90, 1.75, -1.76], [1.0, 0.56, 0.20], 12.0, 8.5, cast_sh),
            PointLight::point([3.90, 1.75, 1.15], [1.0, 0.56, 0.20], 12.0, 8.5, cast_sh),
        ];
        renderer.set_point_lights(&point_lights);
        renderer.set_snapshot_default_ground(false);
        bridge.ingest_imported(&imported, false, renderer);

        let cam_req = args.camera.as_deref().unwrap_or("hero");
        let cam = match cam_req {
            "holdout" => Camera {
                eye: [4.5, 2.2, -3.2],
                target: [-5.5, 2.4, 2.5],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 55.0,
                znear: 0.1,
                zfar: 200.0,
            },
            "hero" => Camera {
                eye: [-9.7, 1.75, 0.1],
                target: [6.0, 3.3, 0.1],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 55.0,
                znear: 0.1,
                zfar: 200.0,
            },
            _ => imported.suggested_camera(),
        };
        let _stats = bridge
            .sync_to_renderer(renderer, Some(cam), sun, &point_lights, &[], &weather)
            .map_err(|e| format!("{e:?}"))?;
        let bg = ReferenceBackground::SolidClear([clear.r as f32, clear.g as f32, clear.b as f32]);
        let tris = imported.total_triangles as u32;
        ("sponza".to_string(), cam, cam_req.to_string(), bg, tris)
    } else {
        // Built-in Aether JSON scene (arena.json, vault.json, agent_demo.json, etc.)
        let raw = fs::read_to_string(scene_path)
            .map_err(|e| format!("read {}: {e}", scene_path.display()))?;
        let doc: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("parse {}: {e}", scene_path.display()))?;
        let name = doc["name"].as_str().unwrap_or(&file_stem).to_string();

        let clear = ClearColor {
            r: 0.03,
            g: 0.04,
            b: 0.07,
            a: 1.0,
        };
        renderer.set_clear(clear);
        let sun = Light {
            direction: [0.35, 0.85, 0.40],
            color: [0.95, 0.96, 1.0],
            intensity: 2.2,
        };
        renderer.set_light(sun);
        let _ = renderer.set_sun_angular_radius(1.5);
        let _ = renderer.set_hdr_environment(None);
        renderer.set_ibl_intensity(0.45);
        let cast_sh = !args.disable_rt_shadows && renderer.has_hardware_ray_tracing();
        let point_lights = vec![
            PointLight::point([0.0, 3.8, 5.2], [1.0, 0.78, 0.35], 28.0, 18.0, cast_sh),
            PointLight::point([0.0, 4.2, -2.0], [0.25, 0.85, 1.0], 22.0, 18.0, cast_sh),
        ];
        renderer.set_point_lights(&point_lights);
        renderer.set_snapshot_default_ground(false);

        let mut meshes = Vec::new();
        let mut materials = Vec::new();
        let mut entities = Vec::new();
        let mut mesh_by_kind: BTreeMap<String, RenderMeshHandle> = BTreeMap::new();
        let mut mat_by_name: BTreeMap<String, RenderMaterialHandle> = BTreeMap::new();

        let mut ensure_mesh = |kind: &str| -> RenderMeshHandle {
            if let Some(&h) = mesh_by_kind.get(kind) {
                return h;
            }
            let h = RenderMeshHandle((meshes.len() + 1) as u32);
            let (vertices, indices) = build_prefab_mesh(kind);
            meshes.push(RenderMeshAsset {
                handle: h,
                vertices,
                indices,
                texcoords: Vec::new(),
                tangents: Vec::new(),
                emission: [0.0; 3],
                generation: 1,
            });
            mesh_by_kind.insert(kind.to_string(), h);
            h
        };

        let mut ensure_mat = |mname: &str| -> RenderMaterialHandle {
            if let Some(&h) = mat_by_name.get(mname) {
                return h;
            }
            let h = RenderMaterialHandle((materials.len() + 1) as u32);
            materials.push(prefab_material_desc(mname, h));
            mat_by_name.insert(mname.to_string(), h);
            h
        };

        // Ground plane
        let plane_mesh = ensure_mesh("plane");
        let ground_mat = ensure_mat("ground_glossy");
        entities.push(RenderEntityDesc {
            id: 1,
            transform: Mat4::IDENTITY.to_cols_array_2d(),
            prev_transform: None,
            mesh: plane_mesh,
            material: ground_mat,
            visible: true,
            cast_shadows: true,
            generation: 1,
        });

        if let Some(arr) = doc["entities"].as_array() {
            for (i, ent) in arr.iter().enumerate() {
                let prefab = ent["prefab"].as_str().unwrap_or("monolith");
                let mat_name = ent["material"].as_str().unwrap_or("metal_dark");
                let pos = ent["position"].as_array().map_or([0.0, 0.0, 0.0], |a| {
                    [
                        a.first().and_then(Value::as_f64).unwrap_or(0.0) as f32,
                        a.get(1).and_then(Value::as_f64).unwrap_or(0.0) as f32,
                        a.get(2).and_then(Value::as_f64).unwrap_or(0.0) as f32,
                    ]
                });
                let scale = ent["scale"].as_f64().unwrap_or(1.0) as f32;
                let mh = ensure_mesh(prefab);
                let math = ensure_mat(mat_name);
                let xform = Mat4::from_translation(Vec3::from_array(pos))
                    * Mat4::from_scale(Vec3::splat(scale));
                entities.push(RenderEntityDesc {
                    id: (i + 2) as u64,
                    transform: xform.to_cols_array_2d(),
                    prev_transform: None,
                    mesh: mh,
                    material: math,
                    visible: true,
                    cast_shadows: true,
                    generation: 1,
                });
            }
        }

        // Camera from JSON
        let cam_obj = &doc["camera"];
        let cx = cam_obj["x"].as_f64().unwrap_or(0.0) as f32;
        let cy = cam_obj["y"].as_f64().unwrap_or(6.0) as f32;
        let cz = cam_obj["z"].as_f64().unwrap_or(16.0) as f32;
        let yaw = cam_obj["yaw"].as_f64().unwrap_or(0.0) as f32;
        let pitch = cam_obj["pitch"].as_f64().unwrap_or(-0.25) as f32;
        let fwd = Vec3::new(
            -yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        )
        .normalize_or_zero();
        let default_cam = Camera {
            eye: [cx, cy, cz],
            target: (Vec3::new(cx, cy, cz) + fwd * 12.0).to_array(),
            up: [0.0, 1.0, 0.0],
            fovy_deg: 45.0,
            znear: 0.1,
            zfar: 200.0,
        };

        let cam_req = args.camera.as_deref().unwrap_or("hero");
        let cam = match cam_req {
            "close_emissive" => Camera {
                eye: [4.2, 3.2, 11.5],
                target: [0.0, 2.0, 2.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 45.0,
                znear: 0.1,
                zfar: 200.0,
            },
            _ => default_cam,
        };

        let snapshot = RenderSceneSnapshot {
            camera: Some(cam.into()),
            directional_light: Some(sun),
            point_lights,
            meshes,
            textures: Vec::new(),
            materials,
            entities,
            ..Default::default()
        };
        let tris: u32 = snapshot
            .entities
            .iter()
            .map(|e| {
                snapshot
                    .meshes
                    .iter()
                    .find(|m| m.handle == e.mesh)
                    .map_or(0, |m| (m.indices.len() / 3) as u32)
            })
            .sum();
        let _stats = renderer
            .try_sync_scene_snapshot(&snapshot)
            .map_err(|e| format!("{e:?}"))?;
        let bg = ReferenceBackground::SolidClear([clear.r as f32, clear.g as f32, clear.b as f32]);
        (name, cam, cam_req.to_string(), bg, tris)
    };

    // Apply optional camera-path JSON or explicit CLI overrides
    if let Some(ref cp) = args.camera_path {
        let raw = fs::read_to_string(cp).map_err(|e| format!("read {}: {e}", cp.display()))?;
        let doc: Value =
            serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", cp.display()))?;
        let key = args.camera.as_deref().unwrap_or("hero");
        if let Some(entry) = doc.get(key) {
            if let Ok(e) = serde_json::from_value::<[f32; 3]>(entry["eye"].clone()) {
                camera.eye = e;
            }
            if let Ok(t) = serde_json::from_value::<[f32; 3]>(entry["target"].clone()) {
                camera.target = t;
            }
            if let Some(f) = entry["fov"].as_f64() {
                camera.fovy_deg = f as f32;
            }
            camera_name = key.to_string();
        }
    }
    if let Some(e) = args.eye {
        camera.eye = e;
        camera_name = "custom".to_string();
    }
    if let Some(t) = args.target {
        camera.target = t;
        camera_name = "custom".to_string();
    }
    if let Some(f) = args.fov {
        camera.fovy_deg = f;
    }

    renderer.set_camera(camera);
    // Re-apply atmosphere, fog, bloom, and clouds=0 AFTER snapshot sync so WeatherSystem::default()
    // cannot trigger POST_WGSL_V2 analytic Rayleigh sky or fog/bloom mismatch against the reference.
    let mut atmo_final = renderer.atmosphere_config();
    atmo_final.enabled = false;
    renderer.set_atmosphere_config(atmo_final);
    renderer.set_atmosphere(0.0, 0.01, [0.0, 0.0, 0.0], 0.0, 0.0);
    renderer.set_volumetric_clouds(VolumetricCloudsConfig {
        coverage: 0.0,
        ..Default::default()
    });
    Ok(LoadedSceneContext {
        scene_name,
        camera,
        camera_name,
        background,
        triangles,
    })
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn main() {
    if let Err(err) = run() {
        eprintln!("aether-refcompare error: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    fs::create_dir_all(&args.out_dir)
        .map_err(|e| format!("create {}: {e}", args.out_dir.display()))?;

    let instance = wgpu::Instance::new(preferred_instance_descriptor(args.backend));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .map_err(|e| format!("no GPU adapter for {:?}: {e}", args.backend))?;

    let rt_shadows = !args.disable_rt_shadows;
    let mut renderer = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
        args.width,
        args.height,
        &adapter,
        rt_shadows,
    ))
    .map_err(|e| format!("open renderer: {e:?}"))?;
    // Opt in to CPU HDR panorama retention ONLY for the offline reference path tracer.
    renderer.set_retain_hdr_panorama_cpu(true);

    let ctx = load_scene_into_renderer(&args, &mut renderer)?;
    let (gpu_name, backend_str) = renderer
        .adapter_info_summary()
        .unwrap_or_else(|| ("unknown".to_string(), format!("{:?}", args.backend)));

    // Apply optional real-time exposure override (used by challenger tests)
    if let Some(exp) = args.rt_exposure_override {
        renderer.set_exposure(exp).map_err(|e| format!("{e:?}"))?;
    }

    // Snapshot every live real-time renderer setting before timing/capture
    let rt_settings = renderer.reference_renderer_settings();
    let tone_map_str = match rt_settings.tone_map {
        ToneMap::Reinhard => "Reinhard",
        ToneMap::AcesFilmic => "AcesFilmic",
        ToneMap::AgX => "AgX",
    };

    // 1. Warm-up frames on real-time path
    renderer.reset_temporal_history();
    for _ in 0..args.warmup {
        let _ = renderer.frame_stats();
    }

    // 2a. Pure GPU timestamp timing (no CPU readback inside timed intervals)
    let gpu_timestamps_supported = renderer.supports_gpu_timestamps();
    let (gpu_total_p50_ms, gpu_total_p95_ms, gpu_total_mean_ms, gpu_pbr_p50_ms, gpu_post_p50_ms) =
        if gpu_timestamps_supported && args.measure_frames > 0 {
            let samples = renderer
                .profile_gpu_frames(args.measure_frames, |_, _, _| Ok(()))
                .map_err(|e| format!("profile_gpu_frames: {e:?}"))?;
            let mut totals: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
            let mut pbrs: Vec<f64> = samples.iter().map(|s| s.pbr_ms).collect();
            let mut posts: Vec<f64> = samples.iter().map(|s| s.post_ms).collect();
            totals.sort_by(|a, b| a.total_cmp(b));
            pbrs.sort_by(|a, b| a.total_cmp(b));
            posts.sort_by(|a, b| a.total_cmp(b));
            let mean = totals.iter().sum::<f64>() / totals.len().max(1) as f64;
            (
                Some(percentile(&totals, 0.50)),
                Some(percentile(&totals, 0.95)),
                Some(mean),
                Some(percentile(&pbrs, 0.50)),
                Some(percentile(&posts, 0.50)),
            )
        } else {
            (None, None, None, None, None)
        };

    // 2b. Wall-clock timing including CPU readback (explicitly separated from GPU timestamps)
    let mut wall_times_ms = Vec::with_capacity(args.measure_frames as usize);
    for _ in 0..args.measure_frames {
        let t0 = Instant::now();
        let _ = renderer.frame_stats();
        let _ = pollster::block_on(renderer.capture_rgba()).map_err(|e| format!("{e:?}"))?;
        wall_times_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    wall_times_ms.sort_by(|a, b| a.total_cmp(b));
    let wall_p50_ms = percentile(&wall_times_ms, 0.50);
    let wall_p95_ms = percentile(&wall_times_ms, 0.95);
    let wall_mean_ms = wall_times_ms.iter().sum::<f64>() / wall_times_ms.len().max(1) as f64;

    // Save warmed-up real-time frame
    let rt_pixels = pollster::block_on(renderer.capture_rgba()).map_err(|e| format!("{e:?}"))?;
    let rt_png_path = args.out_dir.join("realtime.png");
    write_rgba8_png(&rt_png_path, args.width, args.height, &rt_pixels)?;

    // 3. Temporal stability sequence (static, then short camera move + return + settle)
    let temporal_dir = args.out_dir.join("temporal");
    if args.static_frames >= 2 {
        fs::create_dir_all(&temporal_dir)
            .map_err(|e| format!("create {}: {e}", temporal_dir.display()))?;
        for i in 0..args.static_frames {
            let _ = renderer.frame_stats();
            let px = pollster::block_on(renderer.capture_rgba()).map_err(|e| format!("{e:?}"))?;
            write_rgba8_png(
                &temporal_dir.join(format!("static_{i:02}.png")),
                args.width,
                args.height,
                &px,
            )?;
        }

        // Short camera move: smooth lateral pan/orbit out and back to exact target pose
        if args.move_frames > 0 && args.settle_frames >= 2 {
            let base_eye = Vec3::from_array(ctx.camera.eye);
            let base_target = Vec3::from_array(ctx.camera.target);
            let fwd = (base_target - base_eye).normalize_or_zero();
            let right = fwd.cross(Vec3::Y).try_normalize().unwrap_or(Vec3::X);
            let dist = (base_target - base_eye).length().max(1.0);
            let shift_mag = (dist * 0.08).clamp(0.15, 0.9);

            for m in 0..args.move_frames {
                let t = (m as f32 + 1.0) / (args.move_frames as f32 + 1.0);
                let s = (t * PI).sin(); // 0 -> 1 -> >0 so every move frame is displaced before settle_00
                let mut moved = ctx.camera;
                moved.eye = (base_eye + right * (shift_mag * s)).to_array();
                renderer.set_camera(moved);
                let _ = renderer.frame_stats();
            }
            // Restore exact camera pose and capture settle frames
            renderer.set_camera(ctx.camera);
            for s in 0..args.settle_frames {
                let _ = renderer.frame_stats();
                let px =
                    pollster::block_on(renderer.capture_rgba()).map_err(|e| format!("{e:?}"))?;
                write_rgba8_png(
                    &temporal_dir.join(format!("settle_{s:02}.png")),
                    args.width,
                    args.height,
                    &px,
                )?;
            }
        }
    }

    // 4. Offline Reference Path Tracer (always uses exposure=1.0 unless comparing)
    let mut ref_stats_json = Value::Null;
    let mut ref_run2_ms: Option<f64> = None;
    if !args.skip_reference {
        renderer.set_exposure(1.0).map_err(|e| format!("{e:?}"))?;
        let ref_cfg = ReferencePtConfig {
            width: args.width,
            height: args.height,
            spp: args.spp,
            samples_per_batch: 8,
            max_bounces: args.max_bounces,
            seed: args.seed,
            tone_map: rt_settings.tone_map,
            exposure: 1.0,
        };
        let ref_out = renderer
            .render_reference_pt(&ref_cfg, ctx.background)
            .map_err(|e| format!("render_reference_pt: {e:?}"))?;
        write_rgba8_png(
            &args.out_dir.join("reference.png"),
            ref_out.width,
            ref_out.height,
            &ref_out.srgb_rgba8,
        )?;
        ref_stats_json = json!({
            "mode": "offline_reference_path_tracer",
            "spp": ref_out.stats.spp,
            "max_bounces": ref_out.stats.max_bounces,
            "alpha_traversal_cap": 64,
            "seed": ref_out.stats.seed,
            "render_ms": ref_out.stats.render_ms,
            "triangles": ref_out.stats.triangles,
            "emissive_triangles": ref_out.stats.emissive_triangles,
            "denoiser": false,
            "temporal_reuse": false,
            "firefly_clamp": false,
        });

        if let Some(seed2) = args.second_ref_seed {
            let ref_cfg2 = ReferencePtConfig {
                seed: seed2,
                ..ref_cfg
            };
            let ref_out2 = renderer
                .render_reference_pt(&ref_cfg2, ctx.background)
                .map_err(|e| format!("render_reference_pt (run 2): {e:?}"))?;
            write_rgba8_png(
                &args.out_dir.join("reference_run2.png"),
                ref_out2.width,
                ref_out2.height,
                &ref_out2.srgb_rgba8,
            )?;
            ref_run2_ms = Some(ref_out2.stats.render_ms);
        }
    }

    // 5. Write capture_meta.json (no absolute user paths!)
    let meta = json!({
        "scene": ctx.scene_name,
        "camera_name": ctx.camera_name,
        "camera": {
            "eye": ctx.camera.eye,
            "target": ctx.camera.target,
            "up": ctx.camera.up,
            "fovy_deg": ctx.camera.fovy_deg,
            "znear": ctx.camera.znear,
            "zfar": ctx.camera.zfar,
        },
        "resolution": [args.width, args.height],
        "gpu": gpu_name,
        "backend": backend_str,
        "tone_map": tone_map_str,
        "exposure": rt_settings.exposure,
        "triangles": ctx.triangles,
        "renderer_settings": {
            "ssr": rt_settings.ssr,
            "bounce_field": rt_settings.bounce_field,
            "taa": rt_settings.taa,
            "rt_shadows": rt_settings.rt_shadows,
            "rt_gi": rt_settings.rt_gi,
            "half_res_rt_gi": rt_settings.half_res_rt_gi,
            "rt_skylight_samples": rt_settings.rt_skylight_samples,
            "rt_reflection_samples": rt_settings.rt_reflection_samples,
            "ibl_intensity": rt_settings.ibl_intensity,
            "tone_map": tone_map_str,
            "exposure": rt_settings.exposure,
            "atmosphere_enabled": rt_settings.atmosphere_enabled,
            "fog_density": rt_settings.fog_density,
            "bloom_intensity": rt_settings.bloom_intensity,
            "cloud_coverage": rt_settings.cloud_coverage,
            "vignette_intensity": rt_settings.vignette_intensity,
            "render_scale": rt_settings.render_scale,
        },
        "realtime": {
            "warmup_frames": args.warmup,
            "measured_frames": args.measure_frames,
            "gpu_timestamps_supported": gpu_timestamps_supported,
            "gpu_total_p50_ms": gpu_total_p50_ms,
            "gpu_total_p95_ms": gpu_total_p95_ms,
            "gpu_total_mean_ms": gpu_total_mean_ms,
            "gpu_pbr_p50_ms": gpu_pbr_p50_ms,
            "gpu_post_p50_ms": gpu_post_p50_ms,
            "wall_plus_readback_p50_ms": wall_p50_ms,
            "wall_plus_readback_p95_ms": wall_p95_ms,
            "wall_plus_readback_mean_ms": wall_mean_ms,
            "frame_time_p50_ms": gpu_total_p50_ms.unwrap_or(wall_p50_ms),
            "frame_time_p95_ms": gpu_total_p95_ms.unwrap_or(wall_p95_ms),
            "frame_time_mean_ms": gpu_total_mean_ms.unwrap_or(wall_mean_ms),
            "rt_shadows": rt_settings.rt_shadows,
            "taa": rt_settings.taa,
        },
        "temporal_capture": {
            "static_frames": args.static_frames,
            "move_frames": args.move_frames,
            "settle_frames": args.settle_frames,
        },
        "reference": ref_stats_json,
        "reference_run2_seed": args.second_ref_seed,
        "reference_run2_ms": ref_run2_ms,
    });
    fs::write(
        args.out_dir.join("capture_meta.json"),
        serde_json::to_string_pretty(&meta).unwrap() + "\n",
    )
    .map_err(|e| format!("write capture_meta.json: {e}"))?;

    let gpu_str = gpu_total_p50_ms
        .map(|v| format!("{v:.2}ms"))
        .unwrap_or_else(|| "n/a".to_string());
    println!(
        "aether-refcompare ok: scene={} cam={} {}x{} gpu_p50={} wall_p50={:.2}ms ref_spp={}",
        ctx.scene_name, ctx.camera_name, args.width, args.height, gpu_str, wall_p50_ms, args.spp
    );
    Ok(())
}
