use crate::{Result, HEIGHT, WIDTH};
use aether_host::studio::StudioScene;
use aether_render::{Light, Renderer};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

const WARMUP_TICKS: usize = 30;
const MEASURED_TICKS: usize = 60;
const SIMULATION_HZ: u32 = 60;

const EFFECTS: &[&str] = &[
    "direct_shadows",
    "environment_visibility",
    "ambient_occlusion",
    "diffuse_gi",
    "specular_ibl",
    "scene_reflections",
    "ray_tracing",
    "decals",
    "transparency",
    "subsurface_scattering",
    "volumetric_lighting",
    "fog",
    "anti_aliasing",
    "spatial_upscaling",
    "temporal_upscaling",
    "frame_generation",
    "exposure_adaptation",
    "tone_mapping",
    "color_grading",
    "bloom",
    "glare",
    "lens_flares",
    "motion_blur",
    "depth_of_field",
    "film_grain",
    "vignette",
    "chromatic_aberration",
    "distortion",
    "sharpening",
    "dithering",
];

pub async fn run(
    adapter: &wgpu::Adapter,
    studio: &StudioScene,
    info: &wgpu::AdapterInfo,
    output: &Path,
    run_id: &str,
    taa: bool,
    ray_skylight: bool,
) -> Result<()> {
    fs::create_dir_all(output)?;

    let mut renderer = if taa {
        Renderer::open_offscreen_taa_on_adapter(WIDTH, HEIGHT, adapter, ray_skylight).await?
    } else {
        Renderer::open_offscreen_on_adapter(WIDTH, HEIGHT, adapter, ray_skylight).await?
    };

    let meshes = [studio.geometry.clone(), studio.floor.geometry.clone()];
    let materials = [
        Some(studio.indexed_material()),
        Some(studio.floor.material(!ray_skylight).into()),
    ];
    let instances = [studio.instance, studio.floor.instance];
    renderer.set_clear(studio.clear);
    renderer.set_light(Light {
        intensity: 0.0,
        ..Light::default()
    });
    renderer.set_ibl_intensity(studio.environment_intensity);
    renderer.set_hdr_environment(Some(studio.hdr_environment()))?;
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    renderer.set_indexed_materials(&meshes, &materials)?;

    let skylight_rays = if ray_skylight {
        if taa { 4 } else { 32 }
    } else {
        0
    };
    let reflection_rays = if ray_skylight { 1 } else { 0 };
    if ray_skylight {
        renderer.set_ray_traced_skylight_samples(skylight_rays)?;
        renderer.set_ray_traced_reflections(reflection_rays)?;
    }

    if taa {
        renderer.set_temporal_scene(studio.camera, &instances)?;
    } else {
        renderer.set_camera(studio.camera);
        renderer.set_instances(&[studio.instance.mesh, studio.floor.instance.mesh]);
    }

    for _ in 0..WARMUP_TICKS {
        assert!(renderer.frame());
    }

    let samples = renderer.profile_gpu_frames(MEASURED_TICKS as u32, |_, _, _| Ok(()))?;
    assert_eq!(samples.len(), MEASURED_TICKS);

    // Readback the final measured tick's full RGBA8 frame.
    let rgba = renderer.capture_rgba().await?;
    assert_eq!(rgba.len(), (WIDTH * HEIGHT * 4) as usize);

    let ticks: Vec<usize> = (WARMUP_TICKS..WARMUP_TICKS + MEASURED_TICKS).collect();
    let capture_tick = *ticks.last().unwrap();
    let frame_ids_sha256 = sha256_bytes(compact_json(&json!(ticks)).as_bytes());

    let (vp, _) = studio.camera.view_proj(WIDTH as f32 / HEIGHT as f32);
    let geometry_sha256 = hash_geometry(&meshes);
    let transforms_sha256 = sha256_bytes(bytemuck::cast_slice(&[
        studio.instance.mesh.position,
        studio.floor.instance.mesh.position,
    ]));
    let texture_texels_sha256 = hash_studio_textures(studio, !ray_skylight);
    let material_parameters_sha256 = sha256_bytes(
        compact_json(&json!({
            "lantern_albedo": studio.instance.mesh.albedo,
            "lantern_metallic": studio.instance.mesh.metallic,
            "lantern_roughness": studio.instance.mesh.roughness,
            "floor_albedo": studio.floor.instance.mesh.albedo,
            "floor_metallic": studio.floor.instance.mesh.metallic,
            "floor_roughness": studio.floor.instance.mesh.roughness,
        }))
        .as_bytes(),
    );
    let texture_sampling_sha256 =
        sha256_bytes(b"linear-trilinear-repeat-aniso1-srgb-base-emissive-linear-mr-normal");
    let lod_policy_sha256 = sha256_bytes(b"lod0-full-mipchain-no-mesh-lod");
    let camera_path_sha256 = sha256_bytes(
        compact_json(&json!({
            "eye": studio.camera.eye,
            "target": studio.camera.target,
            "up": studio.camera.up,
            "ticks": MEASURED_TICKS,
        }))
        .as_bytes(),
    );
    let camera_projection_sha256 = sha256_bytes(bytemuck::cast_slice(&vp.to_cols_array()));
    let hdr = studio.hdr_environment();
    let decoded_world_radiance_sha256 = sha256_bytes(bytemuck::cast_slice(hdr.rgb));
    let basis_sha256 = sha256_bytes(b"equirect-y-up-rh-yaw0-diffuse32-refl128");
    let sampler_sha256 = sha256_bytes(b"cubemap-linear-mipmap-linear");
    let scene_state_sha256 = sha256_bytes(
        compact_json(&json!({
            "geometry_sha256": geometry_sha256,
            "transforms_sha256": transforms_sha256,
            "camera_path_sha256": camera_path_sha256,
            "decoded_world_radiance_sha256": decoded_world_radiance_sha256,
        }))
        .as_bytes(),
    );

    let triangle_count: usize = meshes.iter().map(|m| m.indices.len() / 3).sum();
    let off = || json!({ "enabled": false, "algorithm": "off", "parameters": {} });
    let mut effects = serde_json::Map::new();
    for &name in EFFECTS {
        effects.insert(name.to_string(), off());
    }
    effects.insert(
        "specular_ibl".into(),
        json!({
            "enabled": true,
            "algorithm": "aether-prefiltered-ggx-cube/1",
            "parameters": { "cube_size": 128, "mip_levels": 8 }
        }),
    );
    effects.insert(
        "tone_mapping".into(),
        json!({
            "enabled": true,
            "algorithm": "reinhard-linear/1",
            "parameters": { "formula": "x/(x+1)" }
        }),
    );
    if taa {
        effects.insert(
            "anti_aliasing".into(),
            json!({
                "enabled": true,
                "algorithm": "aether-taa-halton8/1",
                "parameters": { "jitter_sequence": "halton-2-3-len8", "blend": 0.875, "depth_reject_rel": 0.015 }
            }),
        );
    }
    if ray_skylight {
        effects.insert(
            "environment_visibility".into(),
            json!({
                "enabled": true,
                "algorithm": "aether-hw-rayquery-skylight/1",
                "parameters": { "rays_per_fragment": skylight_rays, "temporal_ign": taa }
            }),
        );
        effects.insert(
            "scene_reflections".into(),
            json!({
                "enabled": true,
                "algorithm": "aether-hw-rayquery-specular/1",
                "parameters": { "rays_per_fragment": reflection_rays, "temporal_ign": taa }
            }),
        );
        effects.insert(
            "ray_tracing".into(),
            json!({
                "enabled": true,
                "algorithm": "wgpu-ray-query-tlas/1",
                "parameters": { "skylight_rays": skylight_rays, "reflection_rays": reflection_rays }
            }),
        );
    } else {
        effects.insert(
            "environment_visibility".into(),
            json!({
                "enabled": true,
                "algorithm": "aether-baked-floor-visibility/1",
                "parameters": { "resolution": 256, "format": "r8" }
            }),
        );
    }

    let os_build = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let adapter_id = format!("{}:{:04x}:{:04x}", info.name, info.vendor, info.device);
    let driver_version = if info.driver_info.is_empty() {
        info.driver.clone()
    } else {
        format!("{} {}", info.driver, info.driver_info)
    };

    let facts = json!({
        "workload": {
            "warmup_ticks": WARMUP_TICKS,
            "measured_ticks": MEASURED_TICKS,
            "frame_ids_sha256": frame_ids_sha256,
            "simulation_hz": SIMULATION_HZ,
            "camera_path_sha256": camera_path_sha256,
            "camera_projection_sha256": camera_projection_sha256,
            "scene_state_sha256": scene_state_sha256,
        },
        "assets": {
            "geometry_sha256": geometry_sha256,
            "transforms_sha256": transforms_sha256,
            "triangle_count": triangle_count,
            "texture_texels_sha256": texture_texels_sha256,
            "material_parameters_sha256": material_parameters_sha256,
            "texture_sampling_sha256": texture_sampling_sha256,
            "lod_policy_sha256": lod_policy_sha256,
        },
        "lighting": {
            "environment": {
                "enabled": true,
                "algorithm": "aether-hdr-cubemap/1",
                "parameters": {
                    "decoded_world_radiance_sha256": decoded_world_radiance_sha256,
                    "basis_sha256": basis_sha256,
                    "sampler_sha256": sampler_sha256,
                    "multiplier": studio.environment_intensity,
                }
            },
            "direct_lights": [],
            "ambient_lights": [],
            "sky_background": {
                "mode": "solid",
                "linear_rgb": [studio.clear.r, studio.clear.g, studio.clear.b],
            }
        },
        "color": {
            "working_primaries": "bt709",
            "working_transfer": "linear",
            "output_primaries": "bt709",
            "output_transfer": "srgb",
            "reference_white_nits": 100.0,
            "exposure": 1.0,
        },
        "targets": {
            "render_px": [WIDTH, HEIGHT],
            "output_px": [WIDTH, HEIGHT],
            "render_scale": 1.0,
            "dynamic_resolution": false,
            "depth_format": "Depth32Float",
            "scene_color_format": if taa { "Rgba16Float->Rgba8UnormSrgb" } else { "Rgba8UnormSrgb" },
        },
        "device": {
            "os_build": os_build,
            "adapter_id": adapter_id,
            "driver_version": driver_version,
            "display_mode": "offscreen-fixed",
        },
        "image": {
            "capture_ticks": [capture_tick],
            "dimensions_px": [WIDTH, HEIGHT],
            "stage": "post-tonemap-srgb",
            "channels": ["R", "G", "B", "A"],
            "pixel_format": "rgba8unorm",
            "alpha_mode": "opaque",
            "orientation": "top-left",
            "color_space": "srgb-bt709",
        },
        "presentation": {
            "mode": "offscreen-readback",
            "entry": "before-submit",
            "exit": "after-post",
            "compositor": "none",
            "vsync": false,
            "refresh_hz": 0,
            "limiter_hz": 0,
            "buffer_count": 1,
        },
        "timing": {
            "domain": "gpu-timestamp-query",
            "begin": "encoder-start",
            "end": "encoder-end",
            "queue_coverage": ["graphics"],
            "presentation_included": false,
            "unit": "ns",
            "frame_ids_sha256": frame_ids_sha256,
            "valid_ticks": MEASURED_TICKS,
            "instrumentation_state": "wgpu-timestamp-queries-only",
        },
        "effects": Value::Object(effects),
    });

    let build_sha256 = sha256_bytes(&fs::read(std::env::current_exe()?)?);

    // Build per-tick hardware timestamp frames in integer nanoseconds (monotonic cursor).
    let mut cursor_ns = 1_000_000u64;
    let mut timing_frames = Vec::with_capacity(MEASURED_TICKS);
    let mut presentation_frames = Vec::with_capacity(MEASURED_TICKS);
    let mut durations_ms = Vec::with_capacity(MEASURED_TICKS);
    for (&tick, sample) in ticks.iter().zip(&samples) {
        let dur_ns = ((sample.total_ms * 1_000_000.0).round() as u64).max(1);
        let start_ns = cursor_ns;
        let end_ns = start_ns + dur_ns;
        cursor_ns = end_ns + 1000;
        durations_ms.push(sample.total_ms);
        timing_frames.push(json!({ "tick": tick, "start_ns": start_ns, "end_ns": end_ns }));
        presentation_frames.push(json!({ "tick": tick, "entry": "before-submit", "exit": "after-post" }));
    }

    let state_payload = compact_json(&json!({
        "run_id": run_id,
        "backend": format!("{:?}", info.backend),
        "adapter": info.name,
        "executed_passes": if taa { ["pbr", "taa-resolve", "post"] } else { ["pbr", "post", "none"] },
        "taa": taa,
        "skylight_rays": skylight_rays,
        "reflection_rays": reflection_rays,
    }));
    let presentation_payload = compact_json(&json!({
        "schema": "aether.render-presentation/1",
        "run_id": run_id,
        "frames": presentation_frames,
    }));
    let timing_payload = compact_json(&json!({
        "schema": "aether.render-timestamps/1",
        "run_id": run_id,
        "frames": timing_frames,
    }));

    let write_artifact = |name: &str, bytes: &[u8]| -> Result<Value> {
        fs::write(output.join(name), bytes)?;
        Ok(json!({ "path": name, "sha256": sha256_bytes(bytes) }))
    };

    let state_payload_ref = write_artifact("state-payload.json", state_payload.as_bytes())?;
    let image_payload_ref = write_artifact("image-payload.rgba", &rgba)?;
    let pres_payload_ref = write_artifact("presentation-payload.json", presentation_payload.as_bytes())?;
    let time_payload_ref = write_artifact("timing-payload.json", timing_payload.as_bytes())?;

    let engine_name = format!("aether-native-{}", format!("{:?}", info.backend).to_lowercase());
    let write_obs = |role: &str, groups: &[&str], payload_ref: Value| -> Result<Value> {
        let mut sub = serde_json::Map::new();
        for &g in groups {
            sub.insert(g.to_string(), facts[g].clone());
        }
        let rec = json!({
            "schema": "aether.render-observation/1",
            "run_id": run_id,
            "engine": engine_name,
            "build_sha256": build_sha256,
            "role": role,
            "facts": Value::Object(sub),
            "payload": payload_ref,
        });
        write_artifact(&format!("{role}.json"), compact_json(&rec).as_bytes())
    };

    let observations = json!({
        "state": write_obs("state", &["workload", "assets", "lighting", "color", "targets", "device", "effects"], state_payload_ref)?,
        "image": write_obs("image", &["image"], image_payload_ref)?,
        "presentation": write_obs("presentation", &["presentation"], pres_payload_ref)?,
        "timing": write_obs("timing", &["timing"], time_payload_ref)?,
    });
    let run_receipt = json!({
        "schema": "aether.render-run/1",
        "run_id": run_id,
        "engine": engine_name,
        "build_sha256": build_sha256,
        "observations": observations,
    });
    fs::write(output.join("run.json"), serde_json::to_string_pretty(&run_receipt)?)?;

    let contract = json!({
        "schema": "aether.render-match/1",
        "facts": facts,
    });
    fs::write(output.join("contract.json"), serde_json::to_string_pretty(&contract)?)?;

    durations_ms.sort_by(f64::total_cmp);
    println!(
        "{}",
        json!({
            "run_id": run_id,
            "engine": engine_name,
            "output": output,
            "taa": taa,
            "ray_skylight": ray_skylight,
            "measured_ticks": MEASURED_TICKS,
            "total_median_ms": durations_ms[durations_ms.len() / 2],
            "total_p95_ms": durations_ms[((durations_ms.len() as f64) * 0.95) as usize],
            "receipt": output.join("run.json"),
            "contract": output.join("contract.json"),
        })
    );
    Ok(())
}

fn hash_geometry(meshes: &[aether_render::IndexedMesh]) -> String {
    let mut h = Sha256::new();
    for m in meshes {
        h.update(bytemuck::cast_slice(&m.vertices));
        h.update(bytemuck::cast_slice(&m.indices));
        h.update(bytemuck::cast_slice(&m.emission));
    }
    hex(&h.finalize())
}

fn hash_studio_textures(studio: &StudioScene, baked_floor: bool) -> String {
    let mut h = Sha256::new();
    let mat = studio.indexed_material();
    for map in [
        mat.textures.base_color,
        mat.textures.metallic_roughness,
        mat.textures.emissive,
        mat.normal_map.map(|n| n.map),
    ]
    .into_iter()
    .flatten()
    {
        h.update(map.width.to_le_bytes());
        h.update(map.height.to_le_bytes());
        h.update(map.rgba);
    }
    let floor = studio.floor.material(baked_floor);
    if let Some(bc) = floor.base_color {
        h.update(bc.width.to_le_bytes());
        h.update(bc.height.to_le_bytes());
        h.update(bc.rgba);
    }
    hex(&h.finalize())
}

fn compact_json(value: &Value) -> String {
    serde_json::to_string(value).expect("serialize JSON")
}

fn sha256_bytes(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
