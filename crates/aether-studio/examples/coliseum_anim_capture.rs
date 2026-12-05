//! Headless offscreen GPU capture for the **Coliseum Synthetic Test Rig Animation Slice** (480 frames @ 30 fps).
//!
//! Run with:
//! ```text
//! cargo run --release -p aether-studio --example coliseum_anim_capture
//! ```
//!
//! Requirements enforced:
//! - Opens a real offscreen GPU (`Renderer::open_offscreen_on_adapter`, preferring hardware RT shadows
//!   with automatic non-RT fallback); fails loudly (exit 1) if no hardware adapter is available or
//!   if the renderer falls back to `RenderBackend::Stub`.
//! - Asserts the loaded `synthetic_coliseum_rig` skeleton (Mixamo 52-bone convention) has 52 joints
//!   (never silently falls back to the 22-bone procedural stickman).
//! - Renders a clean, borderless `960x540` 3D viewport (no Studio UI sidebars) matching the
//!   Coliseum choreography camera frame-for-frame.
//! - Writes 480 standard PNGs (`frame_0000.png`..`frame_0479.png`) and `aether_metrics.json` to
//!   `evidence/animation/2026-12-04-coliseum-synthetic-rig/`.

use aether_core::grasp_affordance::builtin_held_item_affordance;
use aether_core::skinned_primitives::{build_skinned_mesh_for_preset, SkinnedMeshBlueprint};
use aether_core::smart_anim::{FlatGroundQuery, SmartAnimController, SmartAnimInput};
use aether_render::{
    preferred_instance_descriptor, Light, MaterialExtras, MorphTargetDelta, PointLight,
    RenderBackend, RenderCameraDef, RenderEntityDesc, RenderMaterialDesc, RenderMaterialHandle,
    RenderMeshAsset, RenderMeshHandle, RenderSceneSnapshot, Renderer, SkinnedMeshDesc, Vertex,
    MAX_ARKIT_MORPHS,
};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
const HERO_ENTITY_ID: u64 = 10_000;
const RIFLE_BASE_ENTITY_ID: u64 = 20_000;
const CUBE_MESH_HANDLE: RenderMeshHandle = RenderMeshHandle(1);
const HERO_MESH_HANDLE: RenderMeshHandle = RenderMeshHandle(2);

const MAT_SAND_LIGHT: RenderMaterialHandle = RenderMaterialHandle(1);
const MAT_STONE_WARM: RenderMaterialHandle = RenderMaterialHandle(2);
const MAT_HORIZON_SAND: RenderMaterialHandle = RenderMaterialHandle(3);
const MAT_HERO: RenderMaterialHandle = RenderMaterialHandle(4);
const MAT_GUNMETAL: RenderMaterialHandle = RenderMaterialHandle(5);

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct ChoreographyFile {
    fps: f32,
    total_frames: usize,
    duration_s: f32,
    segments: Vec<ChoreoSegment>,
    frames: Vec<ChoreoFrame>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct ChoreoSegment {
    name: String,
    clip: String,
    start_frame: usize,
    end_frame: usize,
    transition_frame: usize,
}

#[derive(Debug, Deserialize)]
struct ChoreoFrame {
    frame: usize,
    time_s: f32,
    segment: String,
    clip: String,
    pos: [f32; 3],
    yaw_rad: f32,
    vel: [f32; 3],
    grounded: bool,
    aiming: bool,
    aim_yaw_rad: f32,
    aim_pitch_rad: f32,
    hit_trigger: bool,
    camera_eye: [f32; 3],
    camera_target: [f32; 3],
    fov_y_deg: f32,
}

#[derive(Debug, Serialize)]
struct PerFrameMetrics {
    frame: usize,
    time_s: f32,
    segment: String,
    expected_clip: String,
    active_clip: String,
    context_state: String,
    left_foot_slide_mm: f32,
    right_foot_slide_mm: f32,
    max_joint_delta_deg: f32,
    max_joint_pos_jump_mm: f32,
    max_limb_penetration_mm: f32,
    solver_ms: f64,
    gpu_ms: f64,
}

#[derive(Debug, Serialize)]
struct TransitionJumpMetric {
    segment: String,
    clip: String,
    transition_frame: usize,
    window_start: usize,
    window_end: usize,
    max_joint_delta_deg: f32,
    max_joint_pos_jump_mm: f32,
    peak_delta_frame: usize,
    peak_jump_frame: usize,
}

#[derive(Debug, Serialize)]
struct MetricsSummary {
    total_frames: usize,
    fps: f32,
    duration_s: f32,
    width: u32,
    height: u32,
    skeleton_joints: usize,
    avg_solver_ms: f64,
    max_solver_ms: f64,
    avg_gpu_ms: f64,
    max_gpu_ms: f64,
    avg_foot_slide_mm: f32,
    max_foot_slide_mm: f32,
    max_joint_delta_deg: f32,
    max_joint_pos_jump_mm: f32,
    max_limb_penetration_mm: f32,
}

#[derive(Debug, Serialize)]
struct CaptureMetricsReport {
    engine: String,
    preset: String,
    asset_source: String,
    rt_shadows_enabled: bool,
    output_format: String,
    summary: MetricsSummary,
    transitions: Vec<TransitionJumpMetric>,
    frames: Vec<PerFrameMetrics>,
}

fn sanitize_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

fn sanitize_vec3(v: Vec3) -> Vec3 {
    Vec3::new(
        sanitize_f32(v.x, 0.0),
        sanitize_f32(v.y, 0.0),
        sanitize_f32(v.z, 0.0),
    )
}

fn wrap_angle(mut a: f32) -> f32 {
    if !a.is_finite() {
        return 0.0;
    }
    while a > PI {
        a -= TAU;
    }
    while a < -PI {
        a += TAU;
    }
    a
}

fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let diff = wrap_angle(b - a);
    wrap_angle(a + diff * t.clamp(0.0, 1.0))
}

fn build_unit_cube_mesh(handle: RenderMeshHandle) -> RenderMeshAsset {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        // +Z
        (
            [0.0, 0.0, 1.0],
            [
                [-0.5, -0.5, 0.5],
                [0.5, -0.5, 0.5],
                [0.5, 0.5, 0.5],
                [-0.5, 0.5, 0.5],
            ],
        ),
        // -Z
        (
            [0.0, 0.0, -1.0],
            [
                [0.5, -0.5, -0.5],
                [-0.5, -0.5, -0.5],
                [-0.5, 0.5, -0.5],
                [0.5, 0.5, -0.5],
            ],
        ),
        // +X
        (
            [1.0, 0.0, 0.0],
            [
                [0.5, -0.5, 0.5],
                [0.5, -0.5, -0.5],
                [0.5, 0.5, -0.5],
                [0.5, 0.5, 0.5],
            ],
        ),
        // -X
        (
            [-1.0, 0.0, 0.0],
            [
                [-0.5, -0.5, -0.5],
                [-0.5, -0.5, 0.5],
                [-0.5, 0.5, 0.5],
                [-0.5, 0.5, -0.5],
            ],
        ),
        // +Y
        (
            [0.0, 1.0, 0.0],
            [
                [-0.5, 0.5, 0.5],
                [0.5, 0.5, 0.5],
                [0.5, 0.5, -0.5],
                [-0.5, 0.5, -0.5],
            ],
        ),
        // -Y
        (
            [0.0, -1.0, 0.0],
            [
                [-0.5, -0.5, -0.5],
                [0.5, -0.5, -0.5],
                [0.5, -0.5, 0.5],
                [-0.5, -0.5, 0.5],
            ],
        ),
    ];

    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    let mut texcoords = Vec::with_capacity(24);
    let mut tangents = Vec::with_capacity(24);
    let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

    for (normal, corners) in faces {
        let base = vertices.len() as u32;
        let t = if normal[1].abs() < 0.9 {
            Vec3::Y.cross(Vec3::from_array(normal)).normalize()
        } else {
            Vec3::X
        };
        for (i, pos) in corners.iter().copied().enumerate() {
            vertices.push(Vertex {
                position: pos,
                normal,
            });
            texcoords.push(uvs[i]);
            tangents.push([t.x, t.y, t.z, 1.0]);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    RenderMeshAsset {
        handle,
        vertices,
        indices,
        texcoords,
        tangents,
        emission: [0.0; 3],
        generation: 1,
    }
}

fn blueprint_to_render_mesh(
    handle: RenderMeshHandle,
    bp: &SkinnedMeshBlueprint,
) -> RenderMeshAsset {
    let vertices: Vec<Vertex> = bp
        .positions
        .iter()
        .zip(bp.normals.iter())
        .map(|(&position, &normal)| Vertex { position, normal })
        .collect();
    RenderMeshAsset {
        handle,
        vertices,
        indices: bp.indices.clone(),
        texcoords: bp.uvs.clone(),
        tangents: bp.tangents.clone(),
        emission: [0.0; 3],
        generation: 1,
    }
}

fn build_static_arena_entities() -> Vec<RenderEntityDesc> {
    let mut entities = Vec::with_capacity(16 * 26 + 1);
    let mut next_id = 1u64;

    // 1m x 1m alternating warm sandstone checkerboard (-8..8 X, -4..22 Z, top surface at y = 0.000)
    for z_idx in -4..22i32 {
        for x_idx in -8..8i32 {
            let is_light = (x_idx + z_idx).rem_euclid(2) == 0;
            let xf = Mat4::from_scale_rotation_translation(
                Vec3::new(1.0, 0.10, 1.0),
                Quat::IDENTITY,
                Vec3::new(x_idx as f32 + 0.5, -0.05, z_idx as f32 + 0.5),
            );
            entities.push(RenderEntityDesc {
                id: next_id,
                transform: xf.to_cols_array_2d(),
                prev_transform: None,
                mesh: CUBE_MESH_HANDLE,
                material: if is_light {
                    MAT_SAND_LIGHT
                } else {
                    MAT_STONE_WARM
                },
                visible: true,
                cast_shadows: false,
                generation: 1,
            });
            next_id += 1;
        }
    }

    // Large outer sandstone horizon plane matching UE 5.8's horizon cleanly (top at y = -0.005)
    let horizon_xf = Mat4::from_scale_rotation_translation(
        Vec3::new(200.0, 0.10, 200.0),
        Quat::IDENTITY,
        Vec3::new(0.0, -0.055, 10.0),
    );
    entities.push(RenderEntityDesc {
        id: next_id,
        transform: horizon_xf.to_cols_array_2d(),
        prev_transform: None,
        mesh: CUBE_MESH_HANDLE,
        material: MAT_HORIZON_SAND,
        visible: true,
        cast_shadows: false,
        generation: 1,
    });

    entities
}

fn build_arena_materials() -> Vec<RenderMaterialDesc> {
    let make = |handle: RenderMaterialHandle,
                base_color_factor: [f32; 4],
                metallic: f32,
                roughness: f32| RenderMaterialDesc {
        handle,
        base_color_factor,
        emissive_factor: [0.0; 3],
        metallic,
        roughness,
        normal_scale: 1.0,
        alpha_cutoff: 0.0,
        double_sided: false,
        alpha_blend: false,
        base_color_tex: None,
        metallic_roughness_tex: None,
        emissive_tex: None,
        normal_tex: None,
        extras: MaterialExtras::default(),
        generation: 1,
    };

    vec![
        make(RenderMaterialHandle(0), [0.6, 0.6, 0.6, 1.0], 0.0, 0.7),
        make(MAT_SAND_LIGHT, [0.76, 0.69, 0.58, 1.0], 0.0, 0.86),
        make(MAT_STONE_WARM, [0.58, 0.52, 0.43, 1.0], 0.0, 0.86),
        make(MAT_HORIZON_SAND, [0.70, 0.63, 0.52, 1.0], 0.0, 0.88),
        make(MAT_HERO, [0.24, 0.26, 0.29, 1.0], 0.22, 0.44),
        make(MAT_GUNMETAL, [0.12, 0.13, 0.15, 1.0], 0.78, 0.30),
    ]
}

fn build_sunlit_sky_hdr(width: u32, height: u32, sun_dir: Vec3) -> Vec<[f32; 3]> {
    let sun = if sun_dir.is_finite() && sun_dir.length_squared() > 1.0e-8 {
        sun_dir.normalize()
    } else {
        Vec3::new(0.4, 0.72, 0.56).normalize()
    };
    let zenith = Vec3::new(0.16, 0.40, 0.82);
    let horizon = Vec3::new(0.82, 0.87, 0.92);
    let ground_bounce = Vec3::new(0.55, 0.49, 0.40);
    let sun_tint = Vec3::new(1.0, 0.92, 0.76);

    let mut rgb = Vec::with_capacity((width as usize) * (height as usize));
    for y in 0..height {
        let v = (y as f32 + 0.5) / (height as f32);
        let theta = v * PI;
        let sin_t = theta.sin();
        let cos_t = theta.cos();
        for x in 0..width {
            let u = (x as f32 + 0.5) / (width as f32);
            // Matches aether_render::HdrEnvironment (+X centered at u=0.5, +Z at u=0.75)
            let phi = (u - 0.5) * TAU;
            let dir = Vec3::new(sin_t * phi.cos(), cos_t, sin_t * phi.sin());

            let color = if v < 0.5 {
                let elev = (1.0 - v * 2.0).clamp(0.0, 1.0);
                let grad = elev.powf(0.65);
                let base_sky = horizon.lerp(zenith, grad);
                let sun_dot = dir.dot(sun).max(0.0);
                let halo = sun_dot.powf(24.0) * 0.45;
                let disc = sun_dot.powf(256.0) * 2.8;
                base_sky + sun_tint * (halo + disc)
            } else {
                ground_bounce
            };

            rgb.push([
                sanitize_f32(color.x, 0.0).clamp(0.0, 65000.0),
                sanitize_f32(color.y, 0.0).clamp(0.0, 65000.0),
                sanitize_f32(color.z, 0.0).clamp(0.0, 65000.0),
            ]);
        }
    }
    rgb
}

fn build_rifle_part_entities(
    world_pos: Vec3,
    world_rot: Quat,
    generation: u64,
) -> Vec<RenderEntityDesc> {
    let specs: [([f32; 3], Vec3, Quat); 5] = [
        // Receiver body
        ([0.055, 0.085, 0.34], Vec3::new(0.0, 0.0, 0.0), Quat::IDENTITY),
        // Barrel + handguard
        ([0.036, 0.044, 0.42], Vec3::new(0.0, 0.015, 0.34), Quat::IDENTITY),
        // Buttstock
        ([0.048, 0.105, 0.24], Vec3::new(0.0, -0.015, -0.26), Quat::IDENTITY),
        // Magazine
        (
            [0.034, 0.145, 0.065],
            Vec3::new(0.0, -0.105, 0.06),
            Quat::from_rotation_x(0.18),
        ),
        // Optic sight
        ([0.042, 0.045, 0.14], Vec3::new(0.0, 0.068, -0.02), Quat::IDENTITY),
    ];

    let mut out = Vec::with_capacity(specs.len());
    for (idx, (scale, local_off, local_rot)) in specs.into_iter().enumerate() {
        let p = sanitize_vec3(world_pos + world_rot * local_off);
        let r = (world_rot * local_rot).normalize();
        let xf = Mat4::from_scale_rotation_translation(Vec3::from_array(scale), r, p);
        out.push(RenderEntityDesc {
            id: RIFLE_BASE_ENTITY_ID + idx as u64,
            transform: xf.to_cols_array_2d(),
            prev_transform: None,
            mesh: CUBE_MESH_HANDLE,
            material: MAT_GUNMETAL,
            visible: true,
            cast_shadows: true,
            generation,
        });
    }
    out
}

// ============================================================================
// Pure-Rust Zero-Dependency Standard PNG Encoder (Uncompressed Stored Deflate)
// ============================================================================

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in bytes {
        a = (a + u32::from(byte)) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }
    (b << 16) | a
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let crc = crc32_ieee(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let expected = (width as usize) * (height as usize) * 4;
    if rgba.len() != expected {
        return Err(format!(
            "PNG RGBA buffer size mismatch: got {}, expected {}",
            rgba.len(),
            expected
        ));
    }

    let row_bytes = (width as usize) * 4;
    let mut raw_scanlines = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..(height as usize) {
        raw_scanlines.push(0u8); // Filter type 0 (None)
        let start = y * row_bytes;
        raw_scanlines.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    // Zlib wrapper with stored (uncompressed) DEFLATE blocks
    let mut zlib = Vec::with_capacity(raw_scanlines.len() + (raw_scanlines.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78); // CMF: deflate, 32K window
    zlib.push(0x01); // FLG: no dict, fastest, (0x7801 % 31 == 0)

    let total_len = raw_scanlines.len();
    let mut offset = 0usize;
    while offset < total_len {
        let block_len = (total_len - offset).min(65_535);
        let is_final = offset + block_len >= total_len;
        zlib.push(if is_final { 0x01 } else { 0x00 });
        let len_u16 = block_len as u16;
        let nlen_u16 = !len_u16;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&nlen_u16.to_le_bytes());
        zlib.extend_from_slice(&raw_scanlines[offset..offset + block_len]);
        offset += block_len;
    }
    let adler = adler32(&raw_scanlines);
    zlib.extend_from_slice(&adler.to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // color type: RGBA
    ihdr[10] = 0; // compression: deflate
    ihdr[11] = 0; // filter: adaptive
    ihdr[12] = 0; // interlace: none
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);
    Ok(png)
}

fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let png_bytes = encode_rgba_png(width, height, rgba)?;
    let file = File::create(path)
        .map_err(|e| format!("failed to create PNG '{}': {e}", path.display()))?;
    let mut writer = BufWriter::new(file);
    writer
        .write_all(&png_bytes)
        .map_err(|e| format!("failed to write PNG '{}': {e}", path.display()))?;
    Ok(())
}

// ============================================================================
// Main Capture Pipeline
// ============================================================================

fn open_real_offscreen_renderer() -> Result<(Renderer, bool), String> {
    #[cfg(windows)]
    let backends = wgpu::Backends::DX12 | wgpu::Backends::VULKAN;
    #[cfg(not(windows))]
    let backends = wgpu::Backends::VULKAN | wgpu::Backends::METAL | wgpu::Backends::GL;

    let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .map_err(|e| format!("FATAL: No hardware GPU adapter available (Law 4 forbids Stub fallback): {e}"))?;

    let info = adapter.get_info();
    let (mut renderer, rt_shadows_enabled) = match pollster::block_on(
        Renderer::open_offscreen_on_adapter(WIDTH, HEIGHT, &adapter, true),
    ) {
        Ok(r) => (r, true),
        Err(rt_err) => {
            eprintln!(
                "COLISEUM_RT_SHADOWS_FALLBACK reason=\"{rt_err}\" (falling back to non-RT offscreen renderer)"
            );
            let r = pollster::block_on(Renderer::open_offscreen_on_adapter(
                WIDTH, HEIGHT, &adapter, false,
            ))
            .map_err(|e| format!("FATAL: Renderer::open_offscreen_on_adapter failed: {e}"))?;
            (r, false)
        }
    };

    println!(
        "COLISEUM_GPU_ADAPTER name=\"{}\" backend={:?} device_type={:?} rt_shadows={}",
        info.name, info.backend, info.device_type, rt_shadows_enabled
    );

    let stats = renderer.frame_stats();
    if stats.backend != RenderBackend::Wgpu {
        return Err(format!(
            "FATAL: Renderer fell back to {:?} instead of RenderBackend::Wgpu (Law 4 violation)",
            stats.backend
        ));
    }
    Ok((renderer, rt_shadows_enabled))
}

fn run_capture() -> Result<(), String> {
    let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let choreo_path = workspace_root
        .join("assets")
        .join("synthetic_coliseum_rig")
        .join("synthetic_coliseum_choreography.json");
    let evidence_dir = workspace_root
        .join("evidence")
        .join("animation")
        .join("2026-12-04-coliseum-synthetic-rig");
    let frames_dir = evidence_dir.join("aether_frames");
    fs::create_dir_all(&frames_dir)
        .map_err(|e| format!("failed to create frames dir '{}': {e}", frames_dir.display()))?;

    let choreo_text = fs::read_to_string(&choreo_path)
        .map_err(|e| format!("failed to read choreography '{}': {e}", choreo_path.display()))?;
    let choreo: ChoreographyFile = serde_json::from_str(&choreo_text)
        .map_err(|e| format!("failed to parse choreography JSON: {e}"))?;
    if choreo.frames.is_empty() {
        return Err("choreography JSON contains 0 frames".to_string());
    }

    // 1. Open real hardware offscreen GPU renderer (fail loudly if Stub/unavailable)
    let (mut renderer, rt_shadows_enabled) = open_real_offscreen_renderer()?;

    // 2. Instantiate 52-bone synthetic test rig (Mixamo 52-bone convention) & assert 52 joints
    let mut ctrl = SmartAnimController::from_preset("synthetic_coliseum_rig");
    let joint_count = ctrl.skeleton().joints.len();
    if joint_count != 52 {
        return Err(format!(
            "FATAL: synthetic_coliseum_rig skeleton has {joint_count} joints, expected 52 (refusing procedural 22-bone fallback)"
        ));
    }
    let mut sa_cfg = ctrl.config().clone();
    sa_cfg.held_item = None;
    ctrl.apply_config(sa_cfg);

    // 3. Build 52-bone GPU skinned mesh and register on GPU
    let bp = build_skinned_mesh_for_preset("synthetic_coliseum_rig", ctrl.skeleton(), None);
    let morph_deltas: Vec<MorphTargetDelta> = bp
        .morph_deltas
        .iter()
        .filter(|d| {
            usize::from(d.channel) < MAX_ARKIT_MORPHS
                && (d.vertex_index as usize) < bp.positions.len()
        })
        .map(|d| MorphTargetDelta {
            channel: d.channel,
            vertex_index: d.vertex_index,
            pos_delta: d.pos_delta,
            normal_delta: d.normal_delta,
        })
        .collect();
    let skin_desc = SkinnedMeshDesc {
        entity_id: HERO_ENTITY_ID,
        indexed_draw_index: None,
        positions: bp.positions.clone(),
        normals: bp.normals.clone(),
        uvs: bp.uvs.clone(),
        tangents: bp.tangents.clone(),
        indices: bp.indices.clone(),
        joints: bp.joints.clone(),
        weights: bp.weights.clone(),
        morph_deltas,
    };
    renderer
        .register_skinned_mesh(&skin_desc)
        .map_err(|e| format!("register_skinned_mesh failed: {e}"))?;

    // 4. Static Coliseum arena geometry, materials, and sunlit 3-point lighting
    let cube_mesh = build_unit_cube_mesh(CUBE_MESH_HANDLE);
    let hero_mesh = blueprint_to_render_mesh(HERO_MESH_HANDLE, &bp);
    let static_entities = build_static_arena_entities();
    let materials = build_arena_materials();

    let sun_rot = Quat::from_euler(
        EulerRot::YXZ,
        34.0_f32.to_radians(),
        -46.0_f32.to_radians(),
        0.0,
    );
    let sun_dir = (-(sun_rot * Vec3::NEG_Z)).normalize();
    let sky_rgb = build_sunlit_sky_hdr(256, 128, sun_dir);
    renderer
        .set_hdr_environment(Some(aether_render::HdrEnvironment {
            width: 256,
            height: 128,
            rgb: &sky_rgb,
        }))
        .map_err(|e| format!("set_hdr_environment failed: {e}"))?;
    let dir_light = Some(Light {
        direction: sun_dir.to_array(),
        color: [1.0, 0.95, 0.86],
        intensity: 3.6,
    });
    let rim_rot = Quat::from_euler(
        EulerRot::YXZ,
        -148.0_f32.to_radians(),
        -30.0_f32.to_radians(),
        0.0,
    );
    let point_lights = vec![
        PointLight::point([-7.0, 4.5, 6.0], [1.0, 0.84, 0.62], 12.0, 28.0, false),
        PointLight::spot(
            [6.5, 5.5, 14.0],
            (rim_rot * Vec3::NEG_Z).normalize().to_array(),
            52.0,
            [0.70, 0.84, 1.0],
            16.0,
            26.0,
            false,
        ),
    ];

    let ground = FlatGroundQuery { ground_y: 0.0 };
    let rifle_affordance = builtin_held_item_affordance("rifle");

    let mut prev_pos = Vec3::from_array(choreo.frames[0].pos);
    let mut prev_yaw = sanitize_f32(choreo.frames[0].yaw_rad, 0.0);
    let mut prev_poses = ctrl.skeleton().rest_poses();
    let mut prev_world_mats = ctrl.skeleton().compute_world_matrices(&prev_poses);
    let mut prev_root_xform =
        Mat4::from_translation(prev_pos) * Mat4::from_quat(Quat::from_rotation_y(prev_yaw));

    let mut frame_metrics: Vec<PerFrameMetrics> = Vec::with_capacity(choreo.frames.len());
    let total_frames = choreo.frames.len();

    for (idx, cf) in choreo.frames.iter().enumerate() {
        let cur_pos = sanitize_vec3(Vec3::from_array(cf.pos));
        let cur_yaw = wrap_angle(sanitize_f32(cf.yaw_rad, 0.0));
        let cur_vel = sanitize_vec3(Vec3::from_array(cf.vel));
        let cam_eye = sanitize_vec3(Vec3::from_array(cf.camera_eye));
        let cam_target = sanitize_vec3(Vec3::from_array(cf.camera_target));
        let fovy_deg = sanitize_f32(cf.fov_y_deg, 45.0).clamp(15.0, 120.0);

        // Look ahead slightly for desired facing yaw so TurnInPlace clips trigger smoothly
        let lookahead_idx = (idx + 8).min(total_frames - 1);
        let desired_yaw = wrap_angle(sanitize_f32(choreo.frames[lookahead_idx].yaw_rad, cur_yaw));

        let t_solver = Instant::now();
        if cf.hit_trigger {
            let fwd = Quat::from_rotation_y(cur_yaw) * Vec3::Z;
            ctrl.inject_hit(Some("Chest"), -fwd * 9.5);
        }

        let mut last_out = None;
        for substep in 0..2 {
            let frac = if substep == 0 { 0.5 } else { 1.0 };
            let sub_pos = prev_pos.lerp(cur_pos, frac);
            let sub_yaw = lerp_angle(prev_yaw, cur_yaw, frac);
            let input = SmartAnimInput {
                world_pos: sub_pos,
                facing_yaw_rad: sub_yaw,
                desired_facing_yaw_rad: desired_yaw,
                velocity_world: cur_vel,
                desired_velocity_world: cur_vel,
                grounded: cf.grounded,
                aiming: cf.aiming,
                aim_yaw_rad: sanitize_f32(cf.aim_yaw_rad, 0.0),
                aim_pitch_rad: sanitize_f32(cf.aim_pitch_rad, 0.0),
                camera_pos_world: None,
                held_object: if cf.aiming {
                    rifle_affordance.clone()
                } else {
                    None
                },
                ..SmartAnimInput::default()
            };
            last_out = Some(ctrl.step(&input, &ground, 1.0 / 60.0));
        }
        let solver_ms = t_solver.elapsed().as_secs_f64() * 1000.0;
        let out = last_out.expect("two substeps always produce SmartAnimOutput");

        let cur_root_xform =
            Mat4::from_translation(cur_pos) * Mat4::from_quat(Quat::from_rotation_y(cur_yaw));
        let metrics = if idx == 0 {
            ctrl.measure_frame_metrics(
                &out.poses,
                &out.poses,
                &out.world_matrices,
                &out.world_matrices,
                cur_root_xform,
                cur_root_xform,
            )
        } else {
            ctrl.measure_frame_metrics(
                &prev_poses,
                &out.poses,
                &prev_world_mats,
                &out.world_matrices,
                prev_root_xform,
                cur_root_xform,
            )
        };

        prev_pos = cur_pos;
        prev_yaw = cur_yaw;
        prev_poses = out.poses.clone();
        prev_world_mats = out.world_matrices.clone();
        prev_root_xform = cur_root_xform;

        // Build per-frame RenderSceneSnapshot (clean borderless 3D viewport)
        let generation = (idx + 1) as u64;
        let mut entities = Vec::with_capacity(static_entities.len() + 6);
        entities.extend_from_slice(&static_entities);

        entities.push(RenderEntityDesc {
            id: HERO_ENTITY_ID,
            transform: cur_root_xform.to_cols_array_2d(),
            prev_transform: None,
            mesh: HERO_MESH_HANDLE,
            material: MAT_HERO,
            visible: true,
            cast_shadows: true,
            generation,
        });

        if let (Some(hpos), Some(hrot)) = (out.held_item_world_pos, out.held_item_world_rot) {
            if hpos.is_finite() && hrot.is_finite() && hrot.length_squared() > 1.0e-8 {
                entities.extend(build_rifle_part_entities(hpos, hrot.normalize(), generation));
            }
        } else if let Some(rh_idx) = ctrl
            .skeleton()
            .joints
            .iter()
            .position(|j| j.name.to_ascii_lowercase().contains("righthand"))
        {
            if let Some(&rh_local) = out.world_matrices.get(rh_idx) {
                let rh_world = cur_root_xform * rh_local;
                let (_, rrot, rpos) = rh_world.to_scale_rotation_translation();
                if rpos.is_finite() && rrot.is_finite() && rrot.length_squared() > 1.0e-8 {
                    entities.extend(build_rifle_part_entities(rpos, rrot.normalize(), generation));
                }
            }
        }

        let snapshot = RenderSceneSnapshot {
            scene_generation: generation,
            camera: Some(RenderCameraDef {
                eye: cam_eye.to_array(),
                target: cam_target.to_array(),
                up: [0.0, 1.0, 0.0],
                fovy_deg,
                znear: 0.1,
                zfar: 500.0,
            }),
            directional_light: dir_light,
            point_lights: point_lights.clone(),
            dynamic_lights: Vec::new(),
            meshes: vec![cube_mesh.clone(), hero_mesh.clone()],
            textures: Vec::new(),
            materials: materials.clone(),
            entities,
            weather: None,
            decals: Vec::new(),
            fog_volumes: Vec::new(),
            water_volumes: Vec::new(),
        };

        let t_gpu = Instant::now();
        renderer
            .try_sync_scene_snapshot(&snapshot)
            .map_err(|e| format!("frame {idx}: try_sync_scene_snapshot failed: {e}"))?;
        renderer
            .upload_skinning_frame_slices(
                HERO_ENTITY_ID,
                &out.gpu_pose.bone_matrices,
                &out.gpu_pose.morph_weights,
            )
            .map_err(|e| format!("frame {idx}: upload_skinning_frame_slices failed: {e}"))?;
        renderer.frame();
        if idx == 0 {
            let st = renderer.frame_stats();
            if !st.gpu || st.backend != RenderBackend::Wgpu {
                return Err(format!(
                    "FATAL: frame 0 did not execute on real GPU (gpu={}, backend={:?})",
                    st.gpu, st.backend
                ));
            }
        }
        let rgba = pollster::block_on(renderer.capture_rgba())
            .map_err(|e| format!("frame {idx}: capture_rgba failed: {e}"))?;
        let gpu_ms = t_gpu.elapsed().as_secs_f64() * 1000.0;

        let png_path = frames_dir.join(format!("frame_{idx:04}.png"));
        write_rgba_png(&png_path, WIDTH, HEIGHT, &rgba)?;

        frame_metrics.push(PerFrameMetrics {
            frame: cf.frame,
            time_s: cf.time_s,
            segment: cf.segment.clone(),
            expected_clip: cf.clip.clone(),
            active_clip: out.telemetry.active_clip,
            context_state: out.telemetry.context_state.as_str().to_string(),
            left_foot_slide_mm: sanitize_f32(metrics.left_foot_slide_mm, 0.0),
            right_foot_slide_mm: sanitize_f32(metrics.right_foot_slide_mm, 0.0),
            max_joint_delta_deg: sanitize_f32(metrics.max_joint_delta_deg, 0.0),
            max_joint_pos_jump_mm: sanitize_f32(metrics.max_joint_pos_jump_mm, 0.0),
            max_limb_penetration_mm: sanitize_f32(metrics.max_limb_penetration_mm, 0.0),
            solver_ms,
            gpu_ms,
        });
    }

    // Compute per-transition ±2 frame window pose jump metrics
    let mut transitions = Vec::new();
    for seg in &choreo.segments {
        if seg.transition_frame == 0 {
            continue;
        }
        let win_start = seg.transition_frame.saturating_sub(2);
        let win_end = (seg.transition_frame + 2).min(frame_metrics.len().saturating_sub(1));
        let mut best_deg = 0.0f32;
        let mut best_mm = 0.0f32;
        let mut peak_deg_frame = seg.transition_frame;
        let mut peak_mm_frame = seg.transition_frame;
        #[allow(clippy::needless_range_loop)]
        for f in win_start..=win_end {
            let m = &frame_metrics[f];
            if m.max_joint_delta_deg > best_deg {
                best_deg = m.max_joint_delta_deg;
                peak_deg_frame = m.frame;
            }
            if m.max_joint_pos_jump_mm > best_mm {
                best_mm = m.max_joint_pos_jump_mm;
                peak_mm_frame = m.frame;
            }
        }
        transitions.push(TransitionJumpMetric {
            segment: seg.name.clone(),
            clip: seg.clip.clone(),
            transition_frame: seg.transition_frame,
            window_start: win_start,
            window_end: win_end,
            max_joint_delta_deg: best_deg,
            max_joint_pos_jump_mm: best_mm,
            peak_delta_frame: peak_deg_frame,
            peak_jump_frame: peak_mm_frame,
        });
    }

    // Aggregate summary statistics
    let count_f64 = frame_metrics.len().max(1) as f64;
    let avg_solver_ms = frame_metrics.iter().map(|m| m.solver_ms).sum::<f64>() / count_f64;
    let max_solver_ms = frame_metrics
        .iter()
        .map(|m| m.solver_ms)
        .fold(0.0f64, f64::max);
    let avg_gpu_ms = frame_metrics.iter().map(|m| m.gpu_ms).sum::<f64>() / count_f64;
    let max_gpu_ms = frame_metrics
        .iter()
        .map(|m| m.gpu_ms)
        .fold(0.0f64, f64::max);
    let avg_foot_slide_mm = (frame_metrics
        .iter()
        .map(|m| m.left_foot_slide_mm.max(m.right_foot_slide_mm) as f64)
        .sum::<f64>()
        / count_f64) as f32;
    let max_foot_slide_mm = frame_metrics
        .iter()
        .map(|m| m.left_foot_slide_mm.max(m.right_foot_slide_mm))
        .fold(0.0f32, f32::max);
    let max_joint_delta_deg = frame_metrics
        .iter()
        .map(|m| m.max_joint_delta_deg)
        .fold(0.0f32, f32::max);
    let max_joint_pos_jump_mm = frame_metrics
        .iter()
        .map(|m| m.max_joint_pos_jump_mm)
        .fold(0.0f32, f32::max);
    let max_limb_penetration_mm = frame_metrics
        .iter()
        .map(|m| m.max_limb_penetration_mm)
        .fold(0.0f32, f32::max);

    let report = CaptureMetricsReport {
        engine: "AetherEngine".to_string(),
        preset: "synthetic_coliseum_rig".to_string(),
        asset_source: "synthetic_blender_script_mannequin".to_string(),
        rt_shadows_enabled,
        output_format: "png".to_string(),
        summary: MetricsSummary {
            total_frames: frame_metrics.len(),
            fps: choreo.fps,
            duration_s: choreo.duration_s,
            width: WIDTH,
            height: HEIGHT,
            skeleton_joints: joint_count,
            avg_solver_ms,
            max_solver_ms,
            avg_gpu_ms,
            max_gpu_ms,
            avg_foot_slide_mm,
            max_foot_slide_mm,
            max_joint_delta_deg,
            max_joint_pos_jump_mm,
            max_limb_penetration_mm,
        },
        transitions,
        frames: frame_metrics,
    };

    let metrics_path = evidence_dir.join("aether_metrics.json");
    let metrics_json = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("failed to serialize aether_metrics.json: {e}"))?;
    fs::write(&metrics_path, metrics_json)
        .map_err(|e| format!("failed to write '{}': {e}", metrics_path.display()))?;

    println!(
        "AETHER_CAPTURE_OK frames={} avg_solver_ms={:.3} avg_gpu_ms={:.3} max_foot_slide_mm={:.2} max_penetration_mm={:.2}",
        report.summary.total_frames,
        report.summary.avg_solver_ms,
        report.summary.avg_gpu_ms,
        report.summary.max_foot_slide_mm,
        report.summary.max_limb_penetration_mm
    );
    Ok(())
}

fn main() {
    let builder = std::thread::Builder::new()
        .name("coliseum-anim-capture".to_string())
        .stack_size(8 * 1024 * 1024);
    let handle = builder
        .spawn(|| {
            if let Err(err) = run_capture() {
                eprintln!("coliseum_anim_capture error: {err}");
                std::process::exit(1);
            }
        })
        .expect("spawn coliseum capture thread");
    if handle.join().is_err() {
        eprintln!("coliseum_anim_capture panicked");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_encoder_produces_valid_header_and_iend() {
        let rgba = vec![128u8, 64, 32, 255, 255, 0, 0, 255];
        let png = encode_rgba_png(2, 1, &rgba).expect("encode 2x1 png");
        assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[png.len() - 12..png.len() - 4], &[0, 0, 0, 0, b'I', b'E', b'N', b'D']);
    }

    #[test]
    fn lerp_angle_wraps_shortest_arc() {
        let a = 170.0_f32.to_radians();
        let b = -170.0_f32.to_radians();
        let mid = lerp_angle(a, b, 0.5);
        assert!((mid.abs() - PI).abs() < 1e-4, "expected +/-PI, got {mid}");
    }

    #[test]
    fn sunlit_sky_hdr_is_finite_and_has_expected_hemispheres() {
        let sky = build_sunlit_sky_hdr(256, 128, Vec3::new(0.4, 0.7, 0.55));
        assert_eq!(sky.len(), 256 * 128);
        for px in &sky {
            assert!(px.iter().all(|c| c.is_finite() && *c >= 0.0 && *c <= 65000.0));
        }
        // Zenith row should be predominantly blue
        assert!(sky[0][2] > sky[0][0]);
        // Lower hemisphere should be warm sandstone ground bounce
        let ground = sky[256 * 100];
        assert!((ground[0] - 0.55).abs() < 1e-4);
        assert!((ground[1] - 0.49).abs() < 1e-4);
        assert!((ground[2] - 0.40).abs() < 1e-4);
    }
}
