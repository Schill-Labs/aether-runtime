//! Offline Reference Path Tracer (`OfflineReferencePathTracer`).
//!
//! Progressive Monte Carlo path tracing on hardware ray tracing (`wgpu_ray_query`
//! compute shader) with:
//! - Full 32-bit float accumulation (`array<vec4<f32>>`, zero f16 drift)
//! - No denoiser, no temporal reuse, no bilateral filter, no firefly clamping
//! - Kulla-Conty (2017) energy-conserving multiscattering GGX + dielectric-diffuse coupling
//!   (plus pure Lambertian mode when `ior <= 1.0` and `metallic == 0.0`)
//! - Power-heuristic Multiple Importance Sampling (MIS) for full-resolution HDRI panoramas
//!   and emissive area triangles
//! - Box-filtered, 1 px wrapped-gutter texture atlases (returns an error on overflow)
//! - Bounded path depth (`max_bounces`, default 8) and 64-hit alpha-cutout traversal cap
//! - Matching of Aether's directional sun (with angular disk), point/spot lights,
//!   tangent-space normal maps, alpha-cutout masks, and display tone mapping.

use crate::pso::PsoDeviceExt;
use crate::bindless::RenderSceneSnapshot;
use crate::{Camera, Light, PointLight, RenderError, ToneMap, Vertex};
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::{Mat3, Mat4, Vec3};
use std::collections::HashMap;
use std::time::Instant;
use wgpu::util::DeviceExt;

const LUT_SIZE: u32 = 64;
const ATLAS_MAX_DIM: u32 = 4096;

/// Snapshot of live `Renderer` settings recorded by reference-compare captures (no `serde`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReferenceRendererSettings {
    pub ssr: bool,
    pub bounce_field: bool,
    pub taa: bool,
    pub rt_shadows: bool,
    pub rt_gi: bool,
    pub half_res_rt_gi: bool,
    pub rt_skylight_samples: u32,
    pub rt_reflection_samples: u32,
    pub ibl_intensity: f32,
    pub tone_map: ToneMap,
    pub exposure: f32,
    pub atmosphere_enabled: bool,
    pub fog_density: f32,
    pub bloom_intensity: f32,
    pub cloud_coverage: f32,
    pub vignette_intensity: f32,
    pub render_scale: f32,
}

/// Configuration for the offline reference path tracer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReferencePtConfig {
    pub width: u32,
    pub height: u32,
    /// Total path samples per pixel (no denoiser, no firefly clamping).
    pub spp: u32,
    /// Samples dispatched per GPU submit (keeps each dispatch well under Windows 2s TDR).
    pub samples_per_batch: u32,
    /// Maximum path bounce depth (excluding primary ray).
    pub max_bounces: u32,
    /// Deterministic RNG seed; two runs with different seeds quantify Monte Carlo noise.
    pub seed: u32,
    /// Tone mapping curve applied to produce `srgb_rgba8` (linear output is unaffected).
    pub tone_map: ToneMap,
    /// Linear exposure multiplier applied before tone mapping.
    pub exposure: f32,
}

impl Default for ReferencePtConfig {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            spp: 256,
            samples_per_batch: 8,
            max_bounces: 8,
            seed: 1,
            tone_map: ToneMap::AcesFilmic,
            exposure: 1.0,
        }
    }
}

/// What primary rays see when they miss all scene geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReferenceBackground {
    /// Sample the environment directly (used for white furnace and open-sky scenes).
    Environment,
    /// Solid linear RGB clear color on primary miss while indirect bounces sample `env`.
    /// Matches Aether's studio / non-atmosphere backdrop behavior.
    SolidClear([f32; 3]),
}

/// Environment radiance field for the reference path tracer.
#[derive(Clone, Debug)]
pub enum ReferenceEnv {
    /// Constant uniform linear radiance in all directions (ideal white furnace).
    Uniform([f32; 3]),
    /// Analytic vertical gradient matching `pbr.rs`: `mix(ground, sky, dir.y * 0.5 + 0.5) * intensity`.
    SkyGradient {
        sky: [f32; 3],
        ground: [f32; 3],
        intensity: f32,
    },
    /// Full-resolution untouched linear HDR equirectangular panorama (2D CDF importance sampled).
    Panorama {
        width: u32,
        height: u32,
        rgb: Vec<[f32; 3]>,
        intensity: f32,
        yaw_deg: f32,
    },
}

/// Directional sun/moon light matching `pbr.rs`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReferenceSunLight {
    /// Normalized direction toward the light.
    pub direction: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
    /// `sin^2(half_angle)` for soft disk sampling (0.0 = delta directional light).
    pub half_angle_sin_sq: f32,
}

impl Default for ReferenceSunLight {
    fn default() -> Self {
        Self {
            direction: [0.0, 1.0, 0.0],
            color: [1.0, 1.0, 1.0],
            intensity: 0.0,
            half_angle_sin_sq: 0.0,
        }
    }
}

/// Point or spot light matching `pbr.rs` attenuation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReferencePointLight {
    pub position: [f32; 3],
    pub radius: f32,
    pub color: [f32; 3],
    pub intensity: f32,
    pub direction: [f32; 3],
    pub outer_cone_cos: f32,
}

impl From<&PointLight> for ReferencePointLight {
    fn from(p: &PointLight) -> Self {
        Self {
            position: p.position,
            radius: p.radius,
            color: p.color,
            intensity: p.intensity,
            direction: p.direction,
            outer_cone_cos: p.outer_cone_cos,
        }
    }
}

/// Material descriptor for the offline reference path tracer.
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceMaterial {
    pub base_color: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    /// Index of refraction (`1.5` => `F0 = 0.04`; `<= 1.0` with `metallic == 0` => pure Lambertian).
    pub ior: f32,
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    pub normal_scale: f32,
    pub base_color_tex: Option<usize>,
    pub metallic_roughness_tex: Option<usize>,
    pub emissive_tex: Option<usize>,
    pub normal_tex: Option<usize>,
}

impl Default for ReferenceMaterial {
    fn default() -> Self {
        Self {
            base_color: [0.8, 0.8, 0.8],
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0; 3],
            ior: 1.5,
            alpha_cutoff: 0.0,
            double_sided: false,
            normal_scale: 1.0,
            base_color_tex: None,
            metallic_roughness_tex: None,
            emissive_tex: None,
            normal_tex: None,
        }
    }
}

impl ReferenceMaterial {
    /// Pure Lambertian diffuse material (`F0 = 0`, zero specular Fresnel — exact Cornell Box).
    pub fn pure_lambertian(albedo: [f32; 3]) -> Self {
        Self {
            base_color: albedo,
            metallic: 0.0,
            roughness: 1.0,
            ior: 1.0,
            ..Default::default()
        }
    }

    /// Pure emissive area light material.
    pub fn emissive(radiance: [f32; 3], double_sided: bool) -> Self {
        Self {
            base_color: [0.0; 3],
            metallic: 0.0,
            roughness: 1.0,
            emissive: radiance,
            ior: 1.0,
            double_sided,
            ..Default::default()
        }
    }
}

/// CPU-side RGBA8 texture input for the reference path tracer.
#[derive(Clone, Debug)]
pub struct ReferenceTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub srgb: bool,
}

/// World-space vertex for the reference path tracer.
#[derive(Clone, Copy, Debug)]
pub struct ReferenceVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub tangent: [f32; 4],
}

/// Complete scene description consumed by `OfflineReferencePathTracer`.
#[derive(Clone, Debug)]
pub struct ReferencePtScene {
    pub camera: Camera,
    pub vertices: Vec<ReferenceVertex>,
    pub indices: Vec<u32>,
    /// Per-triangle material index (length = `indices.len() / 3`).
    pub tri_materials: Vec<u32>,
    pub materials: Vec<ReferenceMaterial>,
    pub textures: Vec<ReferenceTexture>,
    pub env: ReferenceEnv,
    pub background: ReferenceBackground,
    pub sun: ReferenceSunLight,
    pub point_lights: Vec<ReferencePointLight>,
}

impl ReferencePtScene {
    /// Build a standalone empty scene with camera, environment, and background.
    pub fn new(camera: Camera, env: ReferenceEnv, background: ReferenceBackground) -> Self {
        Self {
            camera,
            vertices: Vec::new(),
            indices: Vec::new(),
            tri_materials: Vec::new(),
            materials: Vec::new(),
            textures: Vec::new(),
            env,
            background,
            sun: ReferenceSunLight::default(),
            point_lights: Vec::new(),
        }
    }

    /// Append a mesh with an arbitrary world transform and material index.
    pub fn push_mesh(
        &mut self,
        vertices: &[Vertex],
        indices: &[u32],
        texcoords: &[[f32; 2]],
        tangents: &[[f32; 4]],
        world: Mat4,
        material_idx: u32,
    ) {
        let base_vertex = self.vertices.len() as u32;
        let det = world.determinant();
        let normal_mat = Mat3::from_mat4(world).inverse().transpose();
        for (i, v) in vertices.iter().enumerate() {
            let wp = world.transform_point3(Vec3::from_array(v.position));
            let wn = (normal_mat * Vec3::from_array(v.normal))
                .try_normalize()
                .unwrap_or(Vec3::Y);
            let uv = texcoords.get(i).copied().unwrap_or([0.0; 2]);
            let raw_t = tangents.get(i).copied().unwrap_or([0.0; 4]);
            let tangent = if raw_t[3].abs() > 0.5 {
                let wt = world
                    .transform_vector3(Vec3::new(raw_t[0], raw_t[1], raw_t[2]))
                    .try_normalize()
                    .unwrap_or(Vec3::X);
                let sign = if det < 0.0 { -raw_t[3] } else { raw_t[3] };
                [wt.x, wt.y, wt.z, sign]
            } else {
                [0.0; 4]
            };
            self.vertices.push(ReferenceVertex {
                position: wp.to_array(),
                normal: wn.to_array(),
                uv,
                tangent,
            });
        }
        let flip_winding = det < 0.0;
        for tri in indices.as_chunks::<3>().0 {
            if flip_winding {
                self.indices.push(base_vertex + tri[0]);
                self.indices.push(base_vertex + tri[2]);
                self.indices.push(base_vertex + tri[1]);
            } else {
                self.indices.push(base_vertex + tri[0]);
                self.indices.push(base_vertex + tri[1]);
                self.indices.push(base_vertex + tri[2]);
            }
            self.tri_materials.push(material_idx);
        }
    }

    /// Build a `ReferencePtScene` directly from a `RenderSceneSnapshot` plus Renderer lighting state.
    #[allow(clippy::too_many_arguments)]
    pub fn from_snapshot(
        snapshot: &RenderSceneSnapshot,
        camera: Camera,
        light: Light,
        sun_half_angle_sin_sq: f32,
        point_lights: &[PointLight],
        env: ReferenceEnv,
        background: ReferenceBackground,
    ) -> Self {
        let mut scene = Self::new(camera, env, background);
        let dir = Vec3::from_array(light.direction)
            .try_normalize()
            .unwrap_or(Vec3::Y);
        scene.sun = ReferenceSunLight {
            direction: dir.to_array(),
            color: light.color,
            intensity: light.intensity,
            half_angle_sin_sq: sun_half_angle_sin_sq,
        };
        scene.point_lights = point_lights.iter().map(ReferencePointLight::from).collect();

        let mut tex_index_by_handle: HashMap<u32, usize> = HashMap::new();
        for tex in &snapshot.textures {
            let idx = scene.textures.len();
            tex_index_by_handle.insert(tex.handle.0, idx);
            scene.textures.push(ReferenceTexture {
                width: tex.width,
                height: tex.height,
                rgba: crate::compressed_tex::cpu_rgba(&tex.rgba, tex.compressed.as_deref()).into_owned(),
                srgb: tex.srgb,
            });
        }

        let mut mat_index_by_handle: HashMap<u32, u32> = HashMap::new();
        for mat in &snapshot.materials {
            let idx = scene.materials.len() as u32;
            mat_index_by_handle.insert(mat.handle.0, idx);
            let ior = if mat.extras.ior > 1.0 {
                mat.extras.ior
            } else {
                1.5
            };
            scene.materials.push(ReferenceMaterial {
                base_color: [
                    mat.base_color_factor[0],
                    mat.base_color_factor[1],
                    mat.base_color_factor[2],
                ],
                metallic: mat.metallic,
                roughness: mat.roughness,
                emissive: mat.emissive_factor,
                ior,
                alpha_cutoff: mat.alpha_cutoff,
                double_sided: mat.double_sided,
                normal_scale: mat.normal_scale,
                base_color_tex: mat
                    .base_color_tex
                    .and_then(|h| tex_index_by_handle.get(&h.0).copied()),
                metallic_roughness_tex: mat
                    .metallic_roughness_tex
                    .and_then(|h| tex_index_by_handle.get(&h.0).copied()),
                emissive_tex: mat
                    .emissive_tex
                    .and_then(|h| tex_index_by_handle.get(&h.0).copied()),
                normal_tex: mat
                    .normal_tex
                    .and_then(|h| tex_index_by_handle.get(&h.0).copied()),
            });
        }

        let default_mat_idx = if scene.materials.is_empty() {
            scene.materials.push(ReferenceMaterial::default());
            0
        } else {
            0
        };

        let mesh_by_handle: HashMap<u32, &crate::bindless::RenderMeshAsset> =
            snapshot.meshes.iter().map(|m| (m.handle.0, m)).collect();

        for ent in &snapshot.entities {
            if !ent.visible {
                continue;
            }
            let Some(mesh) = mesh_by_handle.get(&ent.mesh.0) else {
                continue;
            };
            let mat_idx = mat_index_by_handle
                .get(&ent.material.0)
                .copied()
                .unwrap_or(default_mat_idx);
            // If the mesh carries mesh-level emission while the material does not, clone material with emission.
            let final_mat_idx =
                if (mesh.emission[0] > 0.0 || mesh.emission[1] > 0.0 || mesh.emission[2] > 0.0)
                    && scene.materials[mat_idx as usize].emissive == [0.0; 3]
                {
                    let mut m = scene.materials[mat_idx as usize].clone();
                    m.emissive = mesh.emission;
                    let new_idx = scene.materials.len() as u32;
                    scene.materials.push(m);
                    new_idx
                } else {
                    mat_idx
                };
            let world = Mat4::from_cols_array_2d(&ent.transform);
            scene.push_mesh(
                &mesh.vertices,
                &mesh.indices,
                &mesh.texcoords,
                &mesh.tangents,
                world,
                final_mat_idx,
            );
        }

        scene
    }
}

/// Statistics produced by an offline reference render.
#[derive(Clone, Debug)]
pub struct ReferencePtStats {
    pub width: u32,
    pub height: u32,
    pub spp: u32,
    pub max_bounces: u32,
    pub seed: u32,
    pub render_ms: f64,
    pub triangles: u32,
    pub emissive_triangles: u32,
    pub gpu_name: String,
    pub backend: String,
}

/// Output of `OfflineReferencePathTracer`: both raw scene-linear HDR and tone-mapped sRGB8.
#[derive(Clone, Debug)]
pub struct ReferencePtOutput {
    pub width: u32,
    pub height: u32,
    /// Converged linear Rec.709 RGB radiance (`alpha = 1.0`).
    pub linear_rgba32f: Vec<[f32; 4]>,
    /// Display-referred sRGB RGBA8 matching Aether's tone mapper + sRGB OETF.
    pub srgb_rgba8: Vec<u8>,
    pub stats: ReferencePtStats,
}

// ============================================================================
// GPU buffer structs
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RefUniforms {
    inv_view_proj: [[f32; 4]; 4],
    camera_pos_pad: [f32; 4],
    /// x = width, y = height, z = batch_start_sample, w = batch_sample_count
    dims_batch: [u32; 4],
    /// x = max_bounces, y = seed, z = flags (bit0: alpha_masked, bit1: bg_is_solid, bit2: env_is_pano, bit3: env_is_uniform), w = emissive_count
    params: [u32; 4],
    /// rgb = bg solid clear color, w = env_intensity
    bg_clear_env_int: [f32; 4],
    /// rgb = env sky color (or uniform color), w = env_yaw_cos
    env_sky_cos: [f32; 4],
    /// rgb = env ground color, w = env_yaw_sin
    env_ground_sin: [f32; 4],
    /// xyz = sun dir, w = sun intensity
    sun_dir_int: [f32; 4],
    /// rgb = sun color, w = sun_half_angle_sin_sq
    sun_color_sin2: [f32; 4],
    /// x = pano_w, y = pano_h, z = point_light_count, w = 0
    counts: [u32; 4],
    /// x = emissive_total_weight, y = env_total_weight, z = 0, w = 0
    cdf_totals: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RefVertexGpu {
    pos_u: [f32; 4],
    norm_v: [f32; 4],
    tangent: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RefTriangleGpu {
    /// i0, i1, i2, mat_idx
    indices_mat: [u32; 4],
    /// xyz = geometric face normal, w = emissive_pdf_area (0 if non-emissive)
    geo_normal_epdf: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RefMaterialGpu {
    /// rgb = base_color, w = metallic
    albedo_metallic: [f32; 4],
    /// rgb = emissive, w = roughness
    emissive_roughness: [f32; 4],
    /// x = ior, y = alpha_cutoff, z = normal_scale, w = flags (bit0: double_sided)
    ior_cutoff_nscale_flags: [f32; 4],
    /// base_color atlas rect [u0, v0, du, dv]
    base_rect: [f32; 4],
    /// metallic_roughness atlas rect [u0, v0, du, dv]
    mr_rect: [f32; 4],
    /// emissive atlas rect [u0, v0, du, dv]
    emissive_rect: [f32; 4],
    /// normal atlas rect [u0, v0, du, dv]
    normal_rect: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RefPointLightGpu {
    position_radius: [f32; 4],
    color_intensity: [f32; 4],
    direction_cone: [f32; 4],
}

const MAX_REF_POINT_LIGHTS: usize = 128;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RefPointLightBlockGpu {
    lights: [RefPointLightGpu; MAX_REF_POINT_LIGHTS],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EmissiveEntryGpu {
    tri_idx: u32,
    cdf: f32,
    area: f32,
    _pad: f32,
}

// ============================================================================
// Texture atlas packer
// ============================================================================

struct PackedAtlas {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    rects: Vec<[f32; 4]>,
}

fn srgb_u8_to_linear(v: u8) -> f32 {
    let s = f32::from(v) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn downsample_rgba_box(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32, srgb: bool) -> Vec<u8> {
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    for y in 0..dh {
        let y0 = ((y as u64 * sh as u64) / dh as u64) as u32;
        let y1 = ((((y + 1) as u64 * sh as u64) / dh as u64) as u32)
            .max(y0 + 1)
            .min(sh);
        for x in 0..dw {
            let x0 = ((x as u64 * sw as u64) / dw as u64) as u32;
            let x1 = ((((x + 1) as u64 * sw as u64) / dw as u64) as u32)
                .max(x0 + 1)
                .min(sw);
            let mut acc = [0.0_f32; 4];
            let mut count = 0.0_f32;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let si = ((sy * sw + sx) * 4) as usize;
                    if srgb {
                        acc[0] += srgb_u8_to_linear(src[si]);
                        acc[1] += srgb_u8_to_linear(src[si + 1]);
                        acc[2] += srgb_u8_to_linear(src[si + 2]);
                    } else {
                        acc[0] += f32::from(src[si]) / 255.0;
                        acc[1] += f32::from(src[si + 1]) / 255.0;
                        acc[2] += f32::from(src[si + 2]) / 255.0;
                    }
                    acc[3] += f32::from(src[si + 3]) / 255.0;
                    count += 1.0;
                }
            }
            let inv = 1.0 / count.max(1.0);
            let di = ((y * dw + x) * 4) as usize;
            if srgb {
                dst[di] = linear_to_srgb_u8(acc[0] * inv);
                dst[di + 1] = linear_to_srgb_u8(acc[1] * inv);
                dst[di + 2] = linear_to_srgb_u8(acc[2] * inv);
            } else {
                dst[di] = (acc[0] * inv * 255.0).round().clamp(0.0, 255.0) as u8;
                dst[di + 1] = (acc[1] * inv * 255.0).round().clamp(0.0, 255.0) as u8;
                dst[di + 2] = (acc[2] * inv * 255.0).round().clamp(0.0, 255.0) as u8;
            }
            dst[di + 3] = (acc[3] * inv * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    dst
}

fn pack_atlas(
    textures: &[&ReferenceTexture],
    default_pixel: [u8; 4],
    srgb: bool,
) -> Result<PackedAtlas, RenderError> {
    if textures.is_empty() {
        return Ok(PackedAtlas {
            width: 1,
            height: 1,
            rgba: default_pixel.to_vec(),
            rects: Vec::new(),
        });
    }

    // Reserve a 1 px wrapped gutter on all 4 sides of each tile so linear filtering
    // across fract(uv) never bleeds into adjacent atlas tiles.
    let n = textures.len();
    let max_tile = if n <= 4 {
        2046
    } else if n <= 16 {
        1022
    } else if n <= 64 {
        510
    } else {
        254
    };

    let resized: Vec<(u32, u32, Vec<u8>)> = textures
        .iter()
        .map(|t| {
            let tw = t.width.max(1);
            let th = t.height.max(1);
            if tw <= max_tile && th <= max_tile {
                (tw, th, t.rgba.clone())
            } else {
                let scale = (max_tile as f32 / tw.max(th) as f32).min(1.0);
                let nw = ((tw as f32 * scale).round() as u32).max(1);
                let nh = ((th as f32 * scale).round() as u32).max(1);
                (nw, nh, downsample_rgba_box(&t.rgba, tw, th, nw, nh, srgb))
            }
        })
        .collect();

    // Shelf packing into ATLAS_MAX_DIM x ATLAS_MAX_DIM with 1 px border on every side
    let mut atlas_w = 1u32;
    let mut cur_x = 0u32;
    let mut cur_y = 0u32;
    let mut row_h = 0u32;
    let mut placements = Vec::with_capacity(n);
    for (tw, th, _) in &resized {
        let cell_w = tw + 2;
        let cell_h = th + 2;
        if cur_x + cell_w > ATLAS_MAX_DIM {
            cur_x = 0;
            cur_y += row_h;
            row_h = 0;
        }
        if cur_y + cell_h > ATLAS_MAX_DIM || cur_x + cell_w > ATLAS_MAX_DIM {
            return Err(RenderError::Geometry(
                "reference path tracer texture atlas exceeded 4096x4096 capacity",
            ));
        }
        placements.push((cur_x, cur_y, *tw, *th));
        cur_x += cell_w;
        atlas_w = atlas_w.max(cur_x);
        row_h = row_h.max(cell_h);
    }
    let atlas_h = (cur_y + row_h).clamp(1, ATLAS_MAX_DIM);
    let atlas_w = atlas_w.clamp(1, ATLAS_MAX_DIM);
    let mut rgba = vec![0u8; (atlas_w * atlas_h * 4) as usize];
    let mut rects = Vec::with_capacity(n);

    for (i, (px, py, tw, th)) in placements.into_iter().enumerate() {
        let (_, _, ref src) = resized[i];
        let cell_w = tw + 2;
        let cell_h = th + 2;
        for by in 0..cell_h {
            let sy = (by + th - 1) % th;
            for bx in 0..cell_w {
                let sx = (bx + tw - 1) % tw;
                let si = ((sy * tw + sx) * 4) as usize;
                let di = (((py + by) * atlas_w + (px + bx)) * 4) as usize;
                rgba[di..di + 4].copy_from_slice(&src[si..si + 4]);
            }
        }
        rects.push([
            (px + 1) as f32 / atlas_w as f32,
            (py + 1) as f32 / atlas_h as f32,
            tw as f32 / atlas_w as f32,
            th as f32 / atlas_h as f32,
        ]);
    }

    Ok(PackedAtlas {
        width: atlas_w,
        height: atlas_h,
        rgba,
        rects,
    })
}

fn upload_atlas_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    atlas: &PackedAtlas,
    format: wgpu::TextureFormat,
) -> (wgpu::Texture, wgpu::TextureView) {
    let size = wgpu::Extent3d {
        width: atlas.width,
        height: atlas.height,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        tex.as_image_copy(),
        &atlas.rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(atlas.width * 4),
            rows_per_image: Some(atlas.height),
        },
        size,
    );
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

// ============================================================================
// WGSL Shaders: Kulla-Conty LUT + Offline Reference Path Tracer
// ============================================================================

const KULLA_CONTY_LUT_WGSL: &str = r#"
const PI: f32 = 3.14159265359;
const TWO_PI: f32 = 6.28318530718;
const LUT_SIZE: u32 = 64u;
const SAMPLES: u32 = 2048u;

@group(0) @binding(0) var<storage, read_write> lut_buf: array<vec4<f32>>;

fn lambda_ggx(cos_t: f32, a2: f32) -> f32 {
    let c2 = max(cos_t * cos_t, 1.0e-7);
    return 0.5 * (sqrt(1.0 + a2 * (1.0 - c2) / c2) - 1.0);
}

fn sample_vndf_local(v: vec3<f32>, a: f32, u1: f32, u2: f32) -> vec3<f32> {
    let vh = normalize(vec3<f32>(a * v.x, a * v.y, max(v.z, 1.0e-5)));
    let lensq = vh.x * vh.x + vh.y * vh.y;
    let t1 = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(-vh.y, vh.x, 0.0) * inverseSqrt(lensq), lensq > 1.0e-7);
    let t2 = cross(vh, t1);
    let r = sqrt(clamp(u1, 0.0, 0.999999));
    let phi = TWO_PI * u2;
    let p1 = r * cos(phi);
    var p2 = r * sin(phi);
    let s = 0.5 * (1.0 + vh.z);
    p2 = (1.0 - s) * sqrt(max(1.0 - p1 * p1, 0.0)) + s * p2;
    let nh = p1 * t1 + p2 * t2 + sqrt(max(0.0, 1.0 - p1 * p1 - p2 * p2)) * vh;
    return normalize(vec3<f32>(a * nh.x, a * nh.y, max(0.0, nh.z)));
}

@compute @workgroup_size(8, 8, 1)
fn cs_build_lut_2d(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= LUT_SIZE || gid.y >= LUT_SIZE {
        return;
    }
    let nov = clamp((f32(gid.x) + 0.5) / f32(LUT_SIZE), 1.0e-3, 1.0);
    let roughness = clamp((f32(gid.y) + 0.5) / f32(LUT_SIZE), 0.015, 1.0);
    let a = max(roughness * roughness, 0.000225);
    let a2 = a * a;
    let v = vec3<f32>(sqrt(max(1.0 - nov * nov, 0.0)), 0.0, nov);
    let lam_v = lambda_ggx(nov, a2);

    var e_ss = 0.0;
    var f_scale = 0.0;
    var f_bias = 0.0;

    for (var i = 0u; i < SAMPLES; i += 1u) {
        let u1 = (f32(i) + 0.5) / f32(SAMPLES);
        let u2 = (f32(reverseBits(i)) + 0.5) * 2.3283064365386963e-10;
        let h = sample_vndf_local(v, a, u1, u2);
        let l = reflect(-v, h);
        let nol = l.z;
        if nol > 1.0e-5 {
            let voh = clamp(dot(v, h), 0.0, 1.0);
            let lam_l = lambda_ggx(nol, a2);
            // Exact VNDF weight for height-correlated Smith GGX: G2 / G1(v)
            let w = (1.0 + lam_v) / (1.0 + lam_v + lam_l);
            let om = 1.0 - voh;
            let om5 = om * om * om * om * om;
            e_ss += w;
            f_scale += (1.0 - om5) * w;
            f_bias += om5 * w;
        }
    }
    let inv_n = 1.0 / f32(SAMPLES);
    lut_buf[gid.y * LUT_SIZE + gid.x] = vec4<f32>(e_ss * inv_n, f_scale * inv_n, f_bias * inv_n, 0.0);
}

@compute @workgroup_size(64, 1, 1)
fn cs_build_lut_avg(@builtin(global_invocation_id) gid: vec3<u32>) {
    let y = gid.x;
    if y >= LUT_SIZE {
        return;
    }
    var e_avg = 0.0;
    var s_avg = 0.0;
    var b_avg = 0.0;
    let dmu = 1.0 / f32(LUT_SIZE);
    for (var x = 0u; x < LUT_SIZE; x += 1u) {
        let mu = (f32(x) + 0.5) * dmu;
        let val = lut_buf[y * LUT_SIZE + x];
        let w = 2.0 * mu * dmu;
        e_avg += val.x * w;
        s_avg += val.y * w;
        b_avg += val.z * w;
    }
    lut_buf[LUT_SIZE * LUT_SIZE + y] = vec4<f32>(e_avg, s_avg, b_avg, 0.0);
}
"#;

const REFERENCE_PT_WGSL: &str = r#"
enable wgpu_ray_query;

const PI: f32 = 3.14159265359;
const TWO_PI: f32 = 6.28318530718;
const INV_PI: f32 = 0.31830988618;
const LUT_SIZE: u32 = 64u;

struct RefUniforms {
    inv_view_proj: mat4x4<f32>,
    camera_pos_pad: vec4<f32>,
    dims_batch: vec4<u32>,
    params: vec4<u32>,
    bg_clear_env_int: vec4<f32>,
    env_sky_cos: vec4<f32>,
    env_ground_sin: vec4<f32>,
    sun_dir_int: vec4<f32>,
    sun_color_sin2: vec4<f32>,
    counts: vec4<u32>,
    cdf_totals: vec4<f32>,
};

struct RefVertex {
    pos_u: vec4<f32>,
    norm_v: vec4<f32>,
    tangent: vec4<f32>,
};

struct RefTriangle {
    indices_mat: vec4<u32>,
    geo_normal_epdf: vec4<f32>,
};

struct RefMaterial {
    albedo_metallic: vec4<f32>,
    emissive_roughness: vec4<f32>,
    ior_cutoff_nscale_flags: vec4<f32>,
    base_rect: vec4<f32>,
    mr_rect: vec4<f32>,
    emissive_rect: vec4<f32>,
    normal_rect: vec4<f32>,
};

struct RefPointLight {
    position_radius: vec4<f32>,
    color_intensity: vec4<f32>,
    direction_cone: vec4<f32>,
};

struct RefPointLightBlock {
    lights: array<RefPointLight, 128>,
};

struct EmissiveEntry {
    tri_idx: u32,
    cdf: f32,
    area: f32,
    _pad: f32,
};

@group(0) @binding(0) var<uniform> u: RefUniforms;
@group(0) @binding(1) var tlas: acceleration_structure;
@group(0) @binding(2) var<storage, read> vertices: array<RefVertex>;
@group(0) @binding(3) var<storage, read> triangles: array<RefTriangle>;
@group(0) @binding(4) var<storage, read> materials: array<RefMaterial>;
@group(0) @binding(5) var<uniform> point_lights: RefPointLightBlock;
@group(0) @binding(6) var<storage, read> emissive_entries: array<EmissiveEntry>;
@group(0) @binding(7) var<storage, read_write> accum: array<vec4<f32>>;

@group(1) @binding(0) var base_atlas: texture_2d<f32>;
@group(1) @binding(1) var mr_atlas: texture_2d<f32>;
@group(1) @binding(2) var emissive_atlas: texture_2d<f32>;
@group(1) @binding(3) var normal_atlas: texture_2d<f32>;
@group(1) @binding(4) var atlas_sampler: sampler;
@group(1) @binding(5) var<storage, read> lut_buf: array<vec4<f32>>;

@group(2) @binding(0) var<storage, read> env_pano: array<vec4<f32>>;
@group(2) @binding(1) var<storage, read> env_cdf: array<f32>;

fn pcg_u32(state: ptr<function, u32>) -> u32 {
    let old = *state;
    *state = old * 747796405u + 2891336453u;
    let word = ((old >> ((old >> 28u) + 4u)) ^ old) * 277803737u;
    return (word >> 22u) ^ word;
}

fn rand01(state: ptr<function, u32>) -> f32 {
    return f32(pcg_u32(state) >> 8u) * (1.0 / 16777216.0);
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(max(c, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn power_heuristic(a: f32, b: f32) -> f32 {
    let a2 = a * a;
    let b2 = b * b;
    return a2 / max(a2 + b2, 1.0e-12);
}

fn build_basis(n: vec3<f32>) -> mat3x3<f32> {
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.92);
    let t = normalize(cross(up, n));
    let b = cross(n, t);
    return mat3x3<f32>(t, b, n);
}

fn panorama_dir(dir: vec3<f32>) -> vec3<f32> {
    let c = u.env_sky_cos.w;
    let s = u.env_ground_sin.w;
    return vec3<f32>(c * dir.x - s * dir.z, dir.y, s * dir.x + c * dir.z);
}

fn world_from_pano(dir: vec3<f32>) -> vec3<f32> {
    let c = u.env_sky_cos.w;
    let s = u.env_ground_sin.w;
    return vec3<f32>(c * dir.x + s * dir.z, dir.y, -s * dir.x + c * dir.z);
}

fn pano_uv_from_dir(dir: vec3<f32>) -> vec2<f32> {
    let p = panorama_dir(dir);
    let az = select(0.0, atan2(p.z, p.x), abs(p.x) + abs(p.z) > 1.0e-6);
    let u_coord = fract(0.5 + az / TWO_PI);
    let v_coord = clamp(0.5 - asin(clamp(p.y, -1.0, 1.0)) * INV_PI, 0.0, 0.999999);
    return vec2<f32>(u_coord, v_coord);
}

fn eval_env_radiance(dir: vec3<f32>) -> vec3<f32> {
    let flags = u.params.z;
    if (flags & 8u) != 0u {
        // Uniform white furnace / constant environment
        return u.env_sky_cos.rgb;
    }
    if (flags & 4u) != 0u {
        // Full-resolution linear HDR panorama (bilinear)
        let pw = u.counts.x;
        let ph = u.counts.y;
        let uv = pano_uv_from_dir(dir);
        let fx = uv.x * f32(pw) - 0.5;
        let fy = uv.y * f32(ph) - 0.5;
        let x0 = i32(floor(fx));
        let y0 = clamp(i32(floor(fy)), 0, i32(ph) - 1);
        let x1 = x0 + 1;
        let y1 = clamp(y0 + 1, 0, i32(ph) - 1);
        let tx = fx - f32(x0);
        let ty = clamp(fy - f32(y0), 0.0, 1.0);
        let wx0 = u32(((x0 % i32(pw)) + i32(pw)) % i32(pw));
        let wx1 = u32(((x1 % i32(pw)) + i32(pw)) % i32(pw));
        let c00 = env_pano[u32(y0) * pw + wx0].rgb;
        let c10 = env_pano[u32(y0) * pw + wx1].rgb;
        let c01 = env_pano[u32(y1) * pw + wx0].rgb;
        let c11 = env_pano[u32(y1) * pw + wx1].rgb;
        let c = mix(mix(c00, c10, tx), mix(c01, c11, tx), ty);
        return c * u.bg_clear_env_int.w;
    }
    // Analytic sky gradient matching pbr.rs
    return mix(u.env_ground_sin.rgb, u.env_sky_cos.rgb, clamp(dir.y * 0.5 + 0.5, 0.0, 1.0)) * u.bg_clear_env_int.w;
}

fn env_pano_pdf(dir: vec3<f32>) -> f32 {
    if (u.params.z & 4u) == 0u || u.cdf_totals.y <= 0.0 {
        return 0.0;
    }
    let pw = u.counts.x;
    let ph = u.counts.y;
    let p = panorama_dir(dir);
    let sin_dir = max(sqrt(max(1.0 - p.y * p.y, 0.0)), 1.0e-5);
    let uv = pano_uv_from_dir(dir);
    let x = min(u32(uv.x * f32(pw)), pw - 1u);
    let y = min(u32(uv.y * f32(ph)), ph - 1u);
    let theta = (f32(y) + 0.5) / f32(ph) * PI;
    let sin_t = max(sin(theta), 1.0e-5);
    let texel_rgb = env_pano[y * pw + x].rgb;
    let w = max(luma(texel_rgb), 1.0e-5) * sin_t;
    let p_texel = w / u.cdf_totals.y;
    let domega = (TWO_PI / f32(pw)) * (PI / f32(ph)) * sin_dir;
    return p_texel / max(domega, 1.0e-9);
}

fn sample_env_pano(u1: f32, u2: f32, u3: f32, u4: f32) -> vec4<f32> {
    let pw = u.counts.x;
    let ph = u.counts.y;
    // Binary search marginal CDF for row y (stored at env_cdf[0..ph])
    var lo = 0u;
    var hi = ph - 1u;
    while (lo < hi) {
        let mid = (lo + hi) >> 1u;
        if env_cdf[mid] < u1 {
            lo = mid + 1u;
        } else {
            hi = mid;
        }
    }
    let y = lo;
    let row_base = ph + y * pw;
    // Binary search conditional CDF for col x (stored at env_cdf[ph + y*pw ..])
    lo = 0u;
    hi = pw - 1u;
    while (lo < hi) {
        let mid = (lo + hi) >> 1u;
        if env_cdf[row_base + mid] < u2 {
            lo = mid + 1u;
        } else {
            hi = mid;
        }
    }
    let x = lo;

    let u_coord = (f32(x) + u3) / f32(pw);
    let v_coord = (f32(y) + u4) / f32(ph);
    let az = (u_coord - 0.5) * TWO_PI;
    let el = (0.5 - v_coord) * PI;
    let cos_el = cos(el);
    let pdir = vec3<f32>(cos_el * cos(az), sin(el), cos_el * sin(az));
    let wdir = normalize(world_from_pano(pdir));
    let pdf = env_pano_pdf(wdir);
    return vec4<f32>(wdir, pdf);
}

// ============================================================================
// LUT lookup + Energy-Conserving Multiscattering BSDF (Kulla-Conty 2017)
// ============================================================================

fn sample_lut_2d(nov: f32, roughness: f32) -> vec3<f32> {
    let fx = clamp(nov * f32(LUT_SIZE) - 0.5, 0.0, f32(LUT_SIZE - 1u));
    let fy = clamp(roughness * f32(LUT_SIZE) - 0.5, 0.0, f32(LUT_SIZE - 1u));
    let x0 = u32(floor(fx));
    let y0 = u32(floor(fy));
    let x1 = min(x0 + 1u, LUT_SIZE - 1u);
    let y1 = min(y0 + 1u, LUT_SIZE - 1u);
    let tx = fx - f32(x0);
    let ty = fy - f32(y0);
    let c00 = lut_buf[y0 * LUT_SIZE + x0].xyz;
    let c10 = lut_buf[y0 * LUT_SIZE + x1].xyz;
    let c01 = lut_buf[y1 * LUT_SIZE + x0].xyz;
    let c11 = lut_buf[y1 * LUT_SIZE + x1].xyz;
    return mix(mix(c00, c10, tx), mix(c01, c11, tx), ty);
}

fn sample_lut_avg(roughness: f32) -> vec3<f32> {
    let fy = clamp(roughness * f32(LUT_SIZE) - 0.5, 0.0, f32(LUT_SIZE - 1u));
    let y0 = u32(floor(fy));
    let y1 = min(y0 + 1u, LUT_SIZE - 1u);
    let ty = fy - f32(y0);
    let base = LUT_SIZE * LUT_SIZE;
    return mix(lut_buf[base + y0].xyz, lut_buf[base + y1].xyz, ty);
}

fn lambda_ggx(cos_t: f32, a2: f32) -> f32 {
    let c2 = max(cos_t * cos_t, 1.0e-7);
    return 0.5 * (sqrt(1.0 + a2 * (1.0 - c2) / c2) - 1.0);
}

fn d_ggx(noh: f32, a2: f32) -> f32 {
    let d = noh * noh * (a2 - 1.0) + 1.0;
    return a2 / max(PI * d * d, 1.0e-9);
}

fn fresnel_schlick(cos_t: f32, f0: vec3<f32>) -> vec3<f32> {
    let m = clamp(1.0 - cos_t, 0.0, 1.0);
    let m2 = m * m;
    return f0 + (vec3<f32>(1.0) - f0) * (m2 * m2 * m);
}

fn sample_cosine_hemi(n: vec3<f32>, u1: f32, u2: f32) -> vec3<f32> {
    let r = sqrt(clamp(u1, 0.0, 1.0));
    let phi = TWO_PI * u2;
    let local = vec3<f32>(r * cos(phi), r * sin(phi), sqrt(max(1.0 - u1, 0.0)));
    return normalize(build_basis(n) * local);
}

fn sample_ggx_vndf(n: vec3<f32>, v: vec3<f32>, a: f32, u1: f32, u2: f32) -> vec3<f32> {
    let basis = build_basis(n);
    let ve = normalize(transpose(basis) * v);
    let vh = normalize(vec3<f32>(a * ve.x, a * ve.y, max(ve.z, 1.0e-5)));
    let lensq = vh.x * vh.x + vh.y * vh.y;
    let t1 = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(-vh.y, vh.x, 0.0) * inverseSqrt(lensq), lensq > 1.0e-7);
    let t2 = cross(vh, t1);
    let r = sqrt(clamp(u1, 0.0, 0.999999));
    let phi = TWO_PI * u2;
    let p1 = r * cos(phi);
    var p2 = r * sin(phi);
    let s = 0.5 * (1.0 + vh.z);
    p2 = (1.0 - s) * sqrt(max(1.0 - p1 * p1, 0.0)) + s * p2;
    let nh = p1 * t1 + p2 * t2 + sqrt(max(0.0, 1.0 - p1 * p1 - p2 * p2)) * vh;
    let ne = normalize(vec3<f32>(a * nh.x, a * nh.y, max(0.0, nh.z)));
    return normalize(basis * ne);
}

struct BsdfEval {
    f: vec3<f32>,
    pdf: f32,
};

fn compute_p_vndf(nov: f32, albedo: vec3<f32>, metallic: f32, roughness: f32, ior: f32) -> f32 {
    if ior <= 1.0001 && metallic <= 0.0001 {
        return 0.0;
    }
    let r0 = (ior - 1.0) / (ior + 1.0);
    let f0_d = clamp(r0 * r0, 0.0, 0.5);
    let f0 = mix(vec3<f32>(f0_d), albedo, metallic);
    let lut_o = sample_lut_2d(nov, roughness);
    let fss_o = lut_o.y * f0 + vec3<f32>(lut_o.z);
    let lut_a = sample_lut_avg(roughness);
    let f_avg = f0 + (vec3<f32>(1.0) - f0) * (1.0 / 21.0);
    let f_ms = (f_avg * f_avg * lut_a.x) / max(vec3<f32>(1.0) - f_avg * (1.0 - lut_a.x), vec3<f32>(1.0e-5));
    let w_ss = luma(fss_o);
    let w_ms = luma(f_ms * max(1.0 - lut_o.x, 0.0));
    let r_spec = clamp(fss_o + f_ms * max(1.0 - lut_o.x, 0.0), vec3<f32>(0.0), vec3<f32>(1.0));
    let w_diff = (1.0 - metallic) * luma(albedo * max(vec3<f32>(1.0) - r_spec, vec3<f32>(0.0)));
    let w_cos = w_ms + w_diff;
    if w_cos < 1.0e-5 {
        return 1.0;
    }
    return clamp(w_ss / max(w_ss + w_cos, 1.0e-5), 0.05, 0.95);
}

fn eval_bsdf_and_pdf(
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    albedo: vec3<f32>,
    metallic: f32,
    roughness: f32,
    ior: f32,
) -> BsdfEval {
    let nol = dot(n, l);
    let nov = dot(n, v);
    if nol <= 1.0e-5 || nov <= 1.0e-5 {
        return BsdfEval(vec3<f32>(0.0), 0.0);
    }

    // Pure Lambertian mode (exact Cornell Box)
    if ior <= 1.0001 && metallic <= 0.0001 {
        return BsdfEval(albedo * INV_PI, nol * INV_PI);
    }

    let r = clamp(roughness, 0.015, 1.0);
    let a = max(r * r, 0.000225);
    let a2 = a * a;
    let r0 = (ior - 1.0) / (ior + 1.0);
    let f0_d = clamp(r0 * r0, 0.0, 0.5);
    let f0 = mix(vec3<f32>(f0_d), albedo, metallic);

    let h_raw = v + l;
    let h_len = length(h_raw);
    let h = select(n, h_raw / h_len, h_len > 1.0e-6);
    let noh = max(dot(n, h), 0.0);
    let voh = clamp(dot(v, h), 0.0, 1.0);

    let d = d_ggx(noh, a2);
    let lam_v = lambda_ggx(nov, a2);
    let lam_l = lambda_ggx(nol, a2);
    let g1_v = 1.0 / (1.0 + lam_v);
    let g2 = 1.0 / (1.0 + lam_v + lam_l);
    let f_schlick = fresnel_schlick(voh, f0);
    let f_ss = (d * g2 * f_schlick) / max(4.0 * nov * nol, 1.0e-7);

    // Kulla-Conty (2017) multiscattering compensation
    let lut_o = sample_lut_2d(nov, r);
    let lut_i = sample_lut_2d(nol, r);
    let lut_a = sample_lut_avg(r);
    let e_o = lut_o.x;
    let e_i = lut_i.x;
    let e_avg = lut_a.x;
    let f_avg = f0 + (vec3<f32>(1.0) - f0) * (1.0 / 21.0);
    let f_ms = (f_avg * f_avg * e_avg) / max(vec3<f32>(1.0) - f_avg * (1.0 - e_avg), vec3<f32>(1.0e-5));
    let one_minus_eavg = max(1.0 - e_avg, 0.0);
    var spec_ms = vec3<f32>(0.0);
    if one_minus_eavg > 1.0e-5 {
        spec_ms = f_ms * max(1.0 - e_o, 0.0) * max(1.0 - e_i, 0.0) / (PI * one_minus_eavg);
    }

    // Energy-conserving dielectric-diffuse coupling (internal reflection geometric series)
    var f_diff = vec3<f32>(0.0);
    if metallic < 0.9999 {
        let fss_o = lut_o.y * f0 + vec3<f32>(lut_o.z);
        let fss_i = lut_i.y * f0 + vec3<f32>(lut_i.z);
        let fss_avg = lut_a.y * f0 + vec3<f32>(lut_a.z);
        let r_spec_o = clamp(fss_o + f_ms * max(1.0 - e_o, 0.0), vec3<f32>(0.0), vec3<f32>(1.0));
        let r_spec_i = clamp(fss_i + f_ms * max(1.0 - e_i, 0.0), vec3<f32>(0.0), vec3<f32>(1.0));
        let r_spec_avg = clamp(fss_avg + f_ms * one_minus_eavg, vec3<f32>(0.0), vec3<f32>(1.0));
        let t_o = max(vec3<f32>(1.0) - r_spec_o, vec3<f32>(0.0));
        let t_i = max(vec3<f32>(1.0) - r_spec_i, vec3<f32>(0.0));
        let denom = max(vec3<f32>(1.0) - albedo * r_spec_avg, vec3<f32>(1.0e-4));
        f_diff = (1.0 - metallic) * (albedo * INV_PI) * (t_o * t_i) / denom;
    }

    let p_vndf = compute_p_vndf(nov, albedo, metallic, r, ior);
    let pdf_vndf = (d * g1_v) / max(4.0 * nov, 1.0e-7);
    let pdf_cos = nol * INV_PI;
    let pdf = p_vndf * pdf_vndf + (1.0 - p_vndf) * pdf_cos;

    return BsdfEval(f_ss + spec_ms + f_diff, pdf);
}

// ============================================================================
// Ray tracing & hit decoding
// ============================================================================

fn candidate_passes_alpha(cand: RayIntersection) -> bool {
    let tri_idx = cand.primitive_index;
    if tri_idx >= arrayLength(&triangles) {
        return true;
    }
    let tri = triangles[tri_idx];
    let mat_idx = tri.indices_mat.w;
    if mat_idx >= arrayLength(&materials) {
        return true;
    }
    let mat = materials[mat_idx];
    let cutoff = mat.ior_cutoff_nscale_flags.y;
    if cutoff <= 0.0 || mat.base_rect.z <= 0.0 {
        return true;
    }
    let v0 = vertices[tri.indices_mat.x];
    let v1 = vertices[tri.indices_mat.y];
    let v2 = vertices[tri.indices_mat.z];
    let w1 = cand.barycentrics.x;
    let w2 = cand.barycentrics.y;
    let w0 = max(1.0 - w1 - w2, 0.0);
    let uv = fract(w0 * vec2<f32>(v0.pos_u.w, v0.norm_v.w)
        + w1 * vec2<f32>(v1.pos_u.w, v1.norm_v.w)
        + w2 * vec2<f32>(v2.pos_u.w, v2.norm_v.w));
    let alpha = textureSampleLevel(base_atlas, atlas_sampler, mat.base_rect.xy + uv * mat.base_rect.zw, 0.0).a;
    return alpha >= cutoff;
}

fn trace_closest(origin: vec3<f32>, dir: vec3<f32>, t_min: f32) -> RayIntersection {
    var ray: ray_query;
    if (u.params.z & 1u) != 0u {
        rayQueryInitialize(&ray, tlas, RayDesc(0u, 0xffu, t_min, 1.0e6, origin, dir));
        var iter = 0u;
        while (rayQueryProceed(&ray) && iter < 64u) {
            iter += 1u;
            let cand = rayQueryGetCandidateIntersection(&ray);
            if candidate_passes_alpha(cand) {
                rayQueryConfirmIntersection(&ray);
            }
        }
    } else {
        rayQueryInitialize(&ray, tlas, RayDesc(1u, 0xffu, t_min, 1.0e6, origin, dir));
        rayQueryProceed(&ray);
    }
    return rayQueryGetCommittedIntersection(&ray);
}

fn trace_occluded(origin: vec3<f32>, dir: vec3<f32>, t_min: f32, t_max: f32) -> bool {
    var ray: ray_query;
    if (u.params.z & 1u) != 0u {
        rayQueryInitialize(&ray, tlas, RayDesc(4u, 0xffu, t_min, t_max, origin, dir));
        var iter = 0u;
        while (rayQueryProceed(&ray) && iter < 64u) {
            iter += 1u;
            let cand = rayQueryGetCandidateIntersection(&ray);
            if candidate_passes_alpha(cand) {
                rayQueryConfirmIntersection(&ray);
            }
        }
    } else {
        rayQueryInitialize(&ray, tlas, RayDesc(5u, 0xffu, t_min, t_max, origin, dir));
        rayQueryProceed(&ray);
    }
    return rayQueryGetCommittedIntersection(&ray).kind != RAY_QUERY_INTERSECTION_NONE;
}

struct HitInfo {
    pos: vec3<f32>,
    geo_n: vec3<f32>,
    shade_n: vec3<f32>,
    albedo: vec3<f32>,
    metallic: f32,
    roughness: f32,
    emissive: vec3<f32>,
    ior: f32,
    double_sided: bool,
    front_facing: bool,
    emissive_pdf_area: f32,
};

fn decode_hit(hit: RayIntersection, ray_origin: vec3<f32>, ray_dir: vec3<f32>) -> HitInfo {
    let tri = triangles[hit.primitive_index];
    let v0 = vertices[tri.indices_mat.x];
    let v1 = vertices[tri.indices_mat.y];
    let v2 = vertices[tri.indices_mat.z];
    let mat = materials[tri.indices_mat.w];

    let w1 = hit.barycentrics.x;
    let w2 = hit.barycentrics.y;
    let w0 = max(1.0 - w1 - w2, 0.0);

    let pos = w0 * v0.pos_u.xyz + w1 * v1.pos_u.xyz + w2 * v2.pos_u.xyz;
    let uv = fract(w0 * vec2<f32>(v0.pos_u.w, v0.norm_v.w)
        + w1 * vec2<f32>(v1.pos_u.w, v1.norm_v.w)
        + w2 * vec2<f32>(v2.pos_u.w, v2.norm_v.w));

    let raw_geo_n = tri.geo_normal_epdf.xyz;
    let front_facing = dot(raw_geo_n, ray_dir) < 0.0;
    let double_sided = mat.ior_cutoff_nscale_flags.w > 0.5;
    let geo_n = select(-raw_geo_n, raw_geo_n, front_facing);

    let n_interp = w0 * v0.norm_v.xyz + w1 * v1.norm_v.xyz + w2 * v2.norm_v.xyz;
    var shade_n = select(geo_n, normalize(n_interp), dot(n_interp, n_interp) > 1.0e-8);
    if dot(shade_n, geo_n) < 0.0 {
        shade_n = -shade_n;
    }

    // Tangent-space normal map (matching pbr.rs)
    if mat.normal_rect.z > 0.0 {
        let t_interp = w0 * v0.tangent.xyz + w1 * v1.tangent.xyz + w2 * v2.tangent.xyz;
        let t_sign = v0.tangent.w;
        if abs(t_sign) > 0.5 {
            let t_ortho = t_interp - shade_n * dot(t_interp, shade_n);
            if dot(t_ortho, t_ortho) > 1.0e-10 {
                let tangent = normalize(t_ortho);
                let bitangent = cross(shade_n, tangent) * t_sign;
                let enc = textureSampleLevel(normal_atlas, atlas_sampler, mat.normal_rect.xy + uv * mat.normal_rect.zw, 0.0).xyz;
                let local = enc * 2.0 - vec3<f32>(1.0);
                let scale = mat.ior_cutoff_nscale_flags.z;
                let divisor = max(1.0, abs(scale));
                let mapped = (tangent * local.x + bitangent * local.y) * (scale / divisor) + shade_n * (local.z / divisor);
                if dot(mapped, mapped) > 1.0e-10 {
                    let mn = normalize(mapped);
                    if dot(mn, geo_n) > 0.05 {
                        shade_n = mn;
                    }
                }
            }
        }
    }

    var albedo = mat.albedo_metallic.rgb;
    if mat.base_rect.z > 0.0 {
        albedo *= textureSampleLevel(base_atlas, atlas_sampler, mat.base_rect.xy + uv * mat.base_rect.zw, 0.0).rgb;
    }
    albedo = clamp(albedo, vec3<f32>(0.0), vec3<f32>(1.0));

    var metallic = mat.albedo_metallic.w;
    var roughness = mat.emissive_roughness.w;
    if mat.mr_rect.z > 0.0 {
        let mr = textureSampleLevel(mr_atlas, atlas_sampler, mat.mr_rect.xy + uv * mat.mr_rect.zw, 0.0);
        metallic *= mr.b;
        roughness *= mr.g;
    }
    metallic = clamp(metallic, 0.0, 1.0);
    roughness = clamp(roughness, 0.015, 1.0);

    var emissive = mat.emissive_roughness.rgb;
    if mat.emissive_rect.z > 0.0 {
        emissive *= textureSampleLevel(emissive_atlas, atlas_sampler, mat.emissive_rect.xy + uv * mat.emissive_rect.zw, 0.0).rgb;
    }

    return HitInfo(
        pos,
        geo_n,
        shade_n,
        albedo,
        metallic,
        roughness,
        emissive,
        mat.ior_cutoff_nscale_flags.x,
        double_sided,
        front_facing,
        tri.geo_normal_epdf.w,
    );
}

fn ray_offset_origin(pos: vec3<f32>, geo_n: vec3<f32>) -> vec3<f32> {
    let eps = max(1.0e-4, length(pos) * 2.0e-5);
    return pos + geo_n * eps;
}

// ============================================================================
// Direct Lighting (NEE with Power-Heuristic MIS)
// ============================================================================

fn eval_direct_lights(hit: HitInfo, v: vec3<f32>, rng: ptr<function, u32>) -> vec3<f32> {
    var rad = vec3<f32>(0.0);
    let origin = ray_offset_origin(hit.pos, hit.geo_n);

    // 1. Directional Sun / Moon light (exact soft disk or delta)
    if u.sun_dir_int.w > 0.0 {
        let sun_c = normalize(u.sun_dir_int.xyz);
        var l_dir = sun_c;
        let sin2 = u.sun_color_sin2.w;
        if sin2 > 0.0 {
            let b = build_basis(sun_c);
            let h = rand01(rng) * sin2;
            let phi = TWO_PI * rand01(rng);
            let radial = 2.0 * sqrt(h * (1.0 - h));
            l_dir = normalize((1.0 - 2.0 * h) * sun_c + radial * (cos(phi) * b[0] + sin(phi) * b[1]));
        }
        let nol = dot(hit.shade_n, l_dir);
        if nol > 1.0e-5 && dot(hit.geo_n, l_dir) > 0.0 {
            if !trace_occluded(origin, l_dir, 1.0e-4, 1.0e6) {
                let bsdf = eval_bsdf_and_pdf(hit.shade_n, v, l_dir, hit.albedo, hit.metallic, hit.roughness, hit.ior);
                rad += bsdf.f * nol * (u.sun_color_sin2.rgb * u.sun_dir_int.w);
            }
        }
    }

    // 2. Point / Spot lights (exact pbr.rs windowed inverse-square attenuation)
    let pcount = min(u.counts.z, 128u);
    for (var li = 0u; li < pcount; li += 1u) {
        let pl = point_lights.lights[li];
        let to_l = pl.position_radius.xyz - hit.pos;
        let dist_sq = dot(to_l, to_l);
        let radius = pl.position_radius.w;
        if dist_sq >= radius * radius || dist_sq < 1.0e-6 {
            continue;
        }
        let dist = sqrt(dist_sq);
        let l_dir = to_l / dist;
        let nol = dot(hit.shade_n, l_dir);
        if nol <= 1.0e-5 || dot(hit.geo_n, l_dir) <= 0.0 {
            continue;
        }
        var cone = 1.0;
        let outer_cos = pl.direction_cone.w;
        if outer_cos > -0.999 {
            let cos_t = dot(-l_dir, normalize(pl.direction_cone.xyz));
            if cos_t <= outer_cos {
                continue;
            }
            cone = smoothstep(outer_cos, min(outer_cos + 0.12, 0.999), cos_t);
        }
        let ratio = dist / radius;
        let r2 = ratio * ratio;
        let win = max(1.0 - r2 * r2, 0.0);
        let atten = (win * win) / max(dist_sq, 0.001) * cone;
        let to_shadow = pl.position_radius.xyz - origin;
        let shadow_dist = length(to_shadow);
        if shadow_dist > 1.0e-5 {
            let shadow_dir = to_shadow / shadow_dist;
            let max_t = max(shadow_dist - max(2.0e-4, shadow_dist * 1.0e-4), 1.0e-4);
            if !trace_occluded(origin, shadow_dir, 1.0e-4, max_t) {
                let bsdf = eval_bsdf_and_pdf(hit.shade_n, v, l_dir, hit.albedo, hit.metallic, hit.roughness, hit.ior);
                rad += bsdf.f * nol * (pl.color_intensity.rgb * pl.color_intensity.w * atten);
            }
        }
    }

    // 3. HDRI Panorama Importance-Sampled NEE + MIS (only when panorama is bound)
    if (u.params.z & 4u) != 0u && u.cdf_totals.y > 0.0 {
        let sample_d = sample_env_pano(rand01(rng), rand01(rng), rand01(rng), rand01(rng));
        let l_dir = sample_d.xyz;
        let pdf_env = sample_d.w;
        let nol = dot(hit.shade_n, l_dir);
        if pdf_env > 1.0e-8 && nol > 1.0e-5 && dot(hit.geo_n, l_dir) > 0.0 {
            if !trace_occluded(origin, l_dir, 1.0e-4, 1.0e6) {
                let bsdf = eval_bsdf_and_pdf(hit.shade_n, v, l_dir, hit.albedo, hit.metallic, hit.roughness, hit.ior);
                let env_l = eval_env_radiance(l_dir);
                let w_mis = power_heuristic(pdf_env, bsdf.pdf);
                rad += bsdf.f * nol * env_l * (w_mis / pdf_env);
            }
        }
    }

    // 4. Emissive Triangle NEE + MIS
    let em_count = u.params.w;
    if em_count > 0u && u.cdf_totals.x > 0.0 {
        let xi = rand01(rng);
        var lo = 0u;
        var hi = em_count - 1u;
        while (lo < hi) {
            let mid = (lo + hi) >> 1u;
            if emissive_entries[mid].cdf < xi {
                lo = mid + 1u;
            } else {
                hi = mid;
            }
        }
        let entry = emissive_entries[lo];
        let etri = triangles[entry.tri_idx];
        let emat = materials[etri.indices_mat.w];
        let ev0 = vertices[etri.indices_mat.x];
        let ev1 = vertices[etri.indices_mat.y];
        let ev2 = vertices[etri.indices_mat.z];

        // Uniform triangle sampling
        let su1 = sqrt(rand01(rng));
        let b0 = 1.0 - su1;
        let b1 = rand01(rng) * su1;
        let b2 = 1.0 - b0 - b1;
        let l_pos = b0 * ev0.pos_u.xyz + b1 * ev1.pos_u.xyz + b2 * ev2.pos_u.xyz;
        let to_l = l_pos - hit.pos;
        let dist_sq = dot(to_l, to_l);
        if dist_sq > 1.0e-7 {
            let dist = sqrt(dist_sq);
            let l_dir = to_l / dist;
            let nol = dot(hit.shade_n, l_dir);
            let light_n = etri.geo_normal_epdf.xyz;
            let ds = emat.ior_cutoff_nscale_flags.w > 0.5;
            let cos_l = select(dot(light_n, -l_dir), abs(dot(light_n, -l_dir)), ds);
            if nol > 1.0e-5 && dot(hit.geo_n, l_dir) > 0.0 && cos_l > 1.0e-5 {
                let to_shadow = l_pos - origin;
                let shadow_dist = length(to_shadow);
                let shadow_dir = to_shadow / max(shadow_dist, 1.0e-6);
                let max_t = max(shadow_dist - max(2.0e-4, shadow_dist * 1.0e-4), 1.0e-4);
                if shadow_dist > 1.0e-5 && !trace_occluded(origin, shadow_dir, 1.0e-4, max_t) {
                    var em_rad = emat.emissive_roughness.rgb;
                    if emat.emissive_rect.z > 0.0 {
                        let euv = fract(b0 * vec2<f32>(ev0.pos_u.w, ev0.norm_v.w)
                            + b1 * vec2<f32>(ev1.pos_u.w, ev1.norm_v.w)
                            + b2 * vec2<f32>(ev2.pos_u.w, ev2.norm_v.w));
                        em_rad *= textureSampleLevel(emissive_atlas, atlas_sampler, emat.emissive_rect.xy + euv * emat.emissive_rect.zw, 0.0).rgb;
                    }
                    let pdf_area = etri.geo_normal_epdf.w;
                    let pdf_nee = pdf_area * dist_sq / cos_l;
                    if pdf_nee > 1.0e-8 {
                        let bsdf = eval_bsdf_and_pdf(hit.shade_n, v, l_dir, hit.albedo, hit.metallic, hit.roughness, hit.ior);
                        let w_mis = power_heuristic(pdf_nee, bsdf.pdf);
                        rad += bsdf.f * nol * em_rad * (w_mis / pdf_nee);
                    }
                }
            }
        }
    }

    return rad;
}

@compute @workgroup_size(8, 8, 1)
fn cs_reference_pt(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = u.dims_batch.x;
    let h = u.dims_batch.y;
    if gid.x >= w || gid.y >= h {
        return;
    }

    let px_idx = gid.y * w + gid.x;
    let start_s = u.dims_batch.z;
    let count_s = u.dims_batch.w;
    let max_bounces = u.params.x;
    let bg_is_solid = (u.params.z & 2u) != 0u;
    let env_is_pano = (u.params.z & 4u) != 0u;
    let has_emissives = u.params.w > 0u;

    var batch_sum = vec3<f32>(0.0);
    var bg_miss_count = 0u;

    for (var s = 0u; s < count_s; s += 1u) {
        let sample_idx = start_s + s;
        var rng = (px_idx * 747796405u) ^ ((sample_idx + 1u) * 2654435761u) ^ (u.params.y * 2246822519u + 3266489917u);
        _ = pcg_u32(&rng);

        // Subpixel jitter matching wgpu pixel convention
        let jx = rand01(&rng);
        let jy = rand01(&rng);
        let uv = (vec2<f32>(f32(gid.x) + jx, f32(gid.y) + jy)) / vec2<f32>(f32(w), f32(h));
        let ndc_far = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, 1.0, 1.0);
        let wp_far = u.inv_view_proj * ndc_far;
        var ray_o = u.camera_pos_pad.xyz;
        var ray_d = normalize(wp_far.xyz / max(wp_far.w, 1.0e-6) - ray_o);

        var radiance = vec3<f32>(0.0);
        var throughput = vec3<f32>(1.0);
        var prev_bsdf_pdf = 0.0;

        for (var bounce = 0u; bounce <= max_bounces; bounce += 1u) {
            let hit_raw = trace_closest(ray_o, ray_d, select(1.0e-4, 0.001, bounce == 0u));
            if hit_raw.kind == RAY_QUERY_INTERSECTION_NONE {
                if bounce == 0u {
                    if bg_is_solid {
                        bg_miss_count += 1u;
                    } else {
                        radiance += eval_env_radiance(ray_d);
                    }
                } else {
                    let env_l = eval_env_radiance(ray_d);
                    if env_is_pano && u.cdf_totals.y > 0.0 {
                        let pdf_env = env_pano_pdf(ray_d);
                        let w_mis = power_heuristic(prev_bsdf_pdf, pdf_env);
                        radiance += throughput * env_l * w_mis;
                    } else {
                        radiance += throughput * env_l;
                    }
                }
                break;
            }

            let hit = decode_hit(hit_raw, ray_o, ray_d);
            let v = -ray_d;

            // Emissive contribution (weight 1.0 on primary hit, MIS on indirect bounces)
            if any(hit.emissive > vec3<f32>(0.0)) && (hit.front_facing || hit.double_sided) {
                if bounce == 0u || !has_emissives || hit.emissive_pdf_area <= 0.0 {
                    radiance += throughput * hit.emissive;
                } else {
                    let dist_sq = hit_raw.t * hit_raw.t;
                    let cos_l = abs(dot(hit.geo_n, v));
                    let pdf_nee = hit.emissive_pdf_area * dist_sq / max(cos_l, 1.0e-6);
                    let w_mis = power_heuristic(prev_bsdf_pdf, pdf_nee);
                    radiance += throughput * hit.emissive * w_mis;
                }
            }

            if bounce == max_bounces {
                break;
            }

            // Direct lighting (NEE)
            radiance += throughput * eval_direct_lights(hit, v, &rng);

            // Sample next bounce direction from exact mixture BSDF
            let nov = dot(hit.shade_n, v);
            if nov <= 1.0e-5 {
                break;
            }
            let p_vndf = compute_p_vndf(nov, hit.albedo, hit.metallic, hit.roughness, hit.ior);
            let u_lobe = rand01(&rng);
            let u1 = rand01(&rng);
            let u2 = rand01(&rng);
            var next_dir: vec3<f32>;
            if u_lobe < p_vndf {
                let a = max(hit.roughness * hit.roughness, 0.000225);
                let h_vec = sample_ggx_vndf(hit.shade_n, v, a, u1, u2);
                next_dir = reflect(-v, h_vec);
            } else {
                next_dir = sample_cosine_hemi(hit.shade_n, u1, u2);
            }

            let nol = dot(hit.shade_n, next_dir);
            if nol <= 1.0e-5 || dot(hit.geo_n, next_dir) <= 0.0 {
                break;
            }

            let bsdf = eval_bsdf_and_pdf(hit.shade_n, v, next_dir, hit.albedo, hit.metallic, hit.roughness, hit.ior);
            if bsdf.pdf <= 1.0e-8 {
                break;
            }

            throughput *= (bsdf.f * nol) / bsdf.pdf;
            prev_bsdf_pdf = bsdf.pdf;

            // Russian roulette starting after bounce 3 (path depth capped at max_bounces)
            if bounce >= 3u {
                let p_rr = clamp(max(throughput.r, max(throughput.g, throughput.b)), 0.05, 0.99);
                if rand01(&rng) > p_rr {
                    break;
                }
                throughput /= p_rr;
            }

            ray_o = ray_offset_origin(hit.pos, hit.geo_n);
            ray_d = next_dir;
        }

        batch_sum += max(radiance, vec3<f32>(0.0));
    }

    let prev = select(accum[px_idx], vec4<f32>(0.0), start_s == 0u);
    let w_add = select(f32(count_s), f32(bg_miss_count), bg_is_solid);
    accum[px_idx] = prev + vec4<f32>(batch_sum, w_add);
}
"#;

// ============================================================================
// Display tone-mapping & sRGB OETF (exact match to pbr.rs & Rgba8UnormSrgb)
// ============================================================================

fn apply_tone_map(hdr: [f32; 3], mode: ToneMap, exposure: f32) -> [f32; 3] {
    let e = exposure.max(0.0);
    let c = [
        hdr[0].max(0.0) * e,
        hdr[1].max(0.0) * e,
        hdr[2].max(0.0) * e,
    ];
    match mode {
        ToneMap::Reinhard => [
            c[0] / (c[0] + 1.0),
            c[1] / (c[1] + 1.0),
            c[2] / (c[2] + 1.0),
        ],
        ToneMap::AcesFilmic | ToneMap::AgX => {
            // Exact ACES Filmic curve used in pbr.rs & taa.wgsl
            let map_ch = |x: f32| -> f32 {
                ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
            };
            [map_ch(c[0]), map_ch(c[1]), map_ch(c[2])]
        }
    }
}

fn linear_to_srgb_u8(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

// ============================================================================
// Public entry points
// ============================================================================

/// Render a `ReferencePtScene` using an existing hardware-RT-capable `wgpu::Device` & `wgpu::Queue`.
pub fn render_reference_scene_on_device(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    adapter_info: &wgpu::AdapterInfo,
    scene: &ReferencePtScene,
    cfg: &ReferencePtConfig,
) -> Result<ReferencePtOutput, RenderError> {
    let req = wgpu::Features::EXPERIMENTAL_RAY_QUERY;
    if !device.features().contains(req) {
        return Err(RenderError::RequestDevice(
            "hardware ray-query features required for OfflineReferencePathTracer".into(),
        ));
    }

    let t0 = Instant::now();
    let width = cfg.width.max(1);
    let height = cfg.height.max(1);
    let total_spp = cfg.spp.max(1);
    let batch_size = cfg.samples_per_batch.clamp(1, total_spp);

    // 1. Precompute Kulla-Conty 64x64 LUT + 64-entry average table on GPU in one combined buffer
    let lut_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("aether-refpt-lut"),
        size: (LUT_SIZE * LUT_SIZE + LUT_SIZE) as u64 * 16,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    {
        let lut_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-refpt-lut-wgsl"),
            source: wgpu::ShaderSource::Wgsl(KULLA_CONTY_LUT_WGSL.into()),
        });
        let lut_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-refpt-lut-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let lut_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-refpt-lut-pl"),
            bind_group_layouts: &[Some(&lut_bgl)],
            immediate_size: 0,
        });
        let p_2d = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-refpt-lut2d-pipe"),
            layout: Some(&lut_pl),
            module: &lut_shader,
            entry_point: Some("cs_build_lut_2d"),
            compilation_options: Default::default(),
            cache: None,
        });
        let p_avg = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-refpt-lutavg-pipe"),
            layout: Some(&lut_pl),
            module: &lut_shader,
            entry_point: Some("cs_build_lut_avg"),
            compilation_options: Default::default(),
            cache: None,
        });
        let lut_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-refpt-lut-bg"),
            layout: &lut_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: lut_buf.as_entire_binding(),
            }],
        });
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&p_2d);
            pass.set_bind_group(0, &lut_bg, &[]);
            pass.dispatch_workgroups(LUT_SIZE / 8, LUT_SIZE / 8, 1);
            pass.set_pipeline(&p_avg);
            pass.set_bind_group(0, &lut_bg, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        queue.submit([enc.finish()]);
    }

    // 2. Pack texture atlases (base_color, metallic_roughness, emissive, normal)
    let mut base_tex_list: Vec<&ReferenceTexture> = Vec::new();
    let mut base_map: HashMap<usize, usize> = HashMap::new();
    let mut mr_tex_list: Vec<&ReferenceTexture> = Vec::new();
    let mut mr_map: HashMap<usize, usize> = HashMap::new();
    let mut em_tex_list: Vec<&ReferenceTexture> = Vec::new();
    let mut em_map: HashMap<usize, usize> = HashMap::new();
    let mut norm_tex_list: Vec<&ReferenceTexture> = Vec::new();
    let mut norm_map: HashMap<usize, usize> = HashMap::new();

    for m in &scene.materials {
        if let Some(ti) = m.base_color_tex {
            if let Some(t) = scene.textures.get(ti) {
                base_map.entry(ti).or_insert_with(|| {
                    let idx = base_tex_list.len();
                    base_tex_list.push(t);
                    idx
                });
            }
        }
        if let Some(ti) = m.metallic_roughness_tex {
            if let Some(t) = scene.textures.get(ti) {
                mr_map.entry(ti).or_insert_with(|| {
                    let idx = mr_tex_list.len();
                    mr_tex_list.push(t);
                    idx
                });
            }
        }
        if let Some(ti) = m.emissive_tex {
            if let Some(t) = scene.textures.get(ti) {
                em_map.entry(ti).or_insert_with(|| {
                    let idx = em_tex_list.len();
                    em_tex_list.push(t);
                    idx
                });
            }
        }
        if let Some(ti) = m.normal_tex {
            if let Some(t) = scene.textures.get(ti) {
                norm_map.entry(ti).or_insert_with(|| {
                    let idx = norm_tex_list.len();
                    norm_tex_list.push(t);
                    idx
                });
            }
        }
    }

    let base_atlas = pack_atlas(&base_tex_list, [255, 255, 255, 255], true)?;
    let mr_atlas = pack_atlas(&mr_tex_list, [255, 255, 255, 255], false)?;
    let em_atlas = pack_atlas(&em_tex_list, [255, 255, 255, 255], true)?;
    let norm_atlas = pack_atlas(&norm_tex_list, [128, 128, 255, 255], false)?;

    let (_base_tex, base_view) = upload_atlas_texture(
        device,
        queue,
        "aether-refpt-base-atlas",
        &base_atlas,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    );
    let (_mr_tex, mr_view) = upload_atlas_texture(
        device,
        queue,
        "aether-refpt-mr-atlas",
        &mr_atlas,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    let (_em_tex, em_view) = upload_atlas_texture(
        device,
        queue,
        "aether-refpt-em-atlas",
        &em_atlas,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    );
    let (_norm_tex, norm_view) = upload_atlas_texture(
        device,
        queue,
        "aether-refpt-norm-atlas",
        &norm_atlas,
        wgpu::TextureFormat::Rgba8Unorm,
    );

    let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("aether-refpt-atlas-sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });

    // 3. Build GPU materials, vertices, triangles, emissive CDF, and BLAS/TLAS
    let has_alpha_masked = scene.materials.iter().any(|m| m.alpha_cutoff > 0.0);
    let gpu_materials: Vec<RefMaterialGpu> = if scene.materials.is_empty() {
        vec![RefMaterialGpu {
            albedo_metallic: [0.8, 0.8, 0.8, 0.0],
            emissive_roughness: [0.0, 0.0, 0.0, 0.5],
            ior_cutoff_nscale_flags: [1.5, 0.0, 1.0, 0.0],
            base_rect: [0.0; 4],
            mr_rect: [0.0; 4],
            emissive_rect: [0.0; 4],
            normal_rect: [0.0; 4],
        }]
    } else {
        scene
            .materials
            .iter()
            .map(|m| RefMaterialGpu {
                albedo_metallic: [
                    m.base_color[0],
                    m.base_color[1],
                    m.base_color[2],
                    m.metallic,
                ],
                emissive_roughness: [m.emissive[0], m.emissive[1], m.emissive[2], m.roughness],
                ior_cutoff_nscale_flags: [
                    m.ior,
                    m.alpha_cutoff,
                    m.normal_scale,
                    if m.double_sided { 1.0 } else { 0.0 },
                ],
                base_rect: m
                    .base_color_tex
                    .and_then(|ti| base_map.get(&ti))
                    .map_or([0.0; 4], |&ai| base_atlas.rects[ai]),
                mr_rect: m
                    .metallic_roughness_tex
                    .and_then(|ti| mr_map.get(&ti))
                    .map_or([0.0; 4], |&ai| mr_atlas.rects[ai]),
                emissive_rect: m
                    .emissive_tex
                    .and_then(|ti| em_map.get(&ti))
                    .map_or([0.0; 4], |&ai| em_atlas.rects[ai]),
                normal_rect: m
                    .normal_tex
                    .and_then(|ti| norm_map.get(&ti))
                    .map_or([0.0; 4], |&ai| norm_atlas.rects[ai]),
            })
            .collect()
    };

    // Ensure at least one degenerate triangle if scene is empty so BLAS build succeeds
    let (gpu_verts, blas_positions, blas_indices, mut gpu_tris) = if scene.indices.len() >= 3 {
        let gv: Vec<RefVertexGpu> = scene
            .vertices
            .iter()
            .map(|v| RefVertexGpu {
                pos_u: [v.position[0], v.position[1], v.position[2], v.uv[0]],
                norm_v: [v.normal[0], v.normal[1], v.normal[2], v.uv[1]],
                tangent: v.tangent,
            })
            .collect();
        let bp: Vec<[f32; 3]> = scene.vertices.iter().map(|v| v.position).collect();
        let mut tris = Vec::with_capacity(scene.indices.len() / 3);
        for (ti, idx) in scene.indices.as_chunks::<3>().0.iter().enumerate() {
            let p0 = Vec3::from_array(scene.vertices[idx[0] as usize].position);
            let p1 = Vec3::from_array(scene.vertices[idx[1] as usize].position);
            let p2 = Vec3::from_array(scene.vertices[idx[2] as usize].position);
            let gn = (p1 - p0).cross(p2 - p0).try_normalize().unwrap_or(Vec3::Y);
            let mat_idx = scene.tri_materials.get(ti).copied().unwrap_or(0);
            tris.push(RefTriangleGpu {
                indices_mat: [idx[0], idx[1], idx[2], mat_idx],
                geo_normal_epdf: [gn.x, gn.y, gn.z, 0.0],
            });
        }
        (gv, bp, scene.indices.clone(), tris)
    } else {
        let gv = vec![
            RefVertexGpu {
                pos_u: [0.0, -1e5, 0.0, 0.0],
                norm_v: [0.0, 1.0, 0.0, 0.0],
                tangent: [0.0; 4],
            };
            3
        ];
        let bp = vec![[0.0, -1e5, 0.0]; 3];
        let bi = vec![0u32, 1, 2];
        let tris = vec![RefTriangleGpu {
            indices_mat: [0, 1, 2, 0],
            geo_normal_epdf: [0.0, 1.0, 0.0, 0.0],
        }];
        (gv, bp, bi, tris)
    };

    // Build Emissive Triangle CDF
    let mut emissive_raw: Vec<(u32, f32, f32)> = Vec::new(); // (tri_idx, weight, area)
    let mut emissive_total_w = 0.0_f64;
    for (ti, tri) in gpu_tris.iter().enumerate() {
        let mat = &gpu_materials[tri.indices_mat[3] as usize];
        let em_luma = 0.2126 * mat.emissive_roughness[0]
            + 0.7152 * mat.emissive_roughness[1]
            + 0.0722 * mat.emissive_roughness[2];
        if em_luma > 1.0e-5 {
            let p0 = Vec3::from_array(blas_positions[tri.indices_mat[0] as usize]);
            let p1 = Vec3::from_array(blas_positions[tri.indices_mat[1] as usize]);
            let p2 = Vec3::from_array(blas_positions[tri.indices_mat[2] as usize]);
            let area = 0.5 * (p1 - p0).cross(p2 - p0).length();
            if area > 1.0e-9 {
                let w = em_luma * area;
                emissive_total_w += w as f64;
                emissive_raw.push((ti as u32, w, area));
            }
        }
    }

    let emissive_count = emissive_raw.len() as u32;
    let mut emissive_entries = Vec::with_capacity(emissive_raw.len().max(1));
    if emissive_count > 0 && emissive_total_w > 0.0 {
        let mut running = 0.0_f64;
        for (tri_idx, w, area) in emissive_raw {
            running += w as f64;
            let pdf_area = (w as f64 / emissive_total_w) as f32 / area;
            gpu_tris[tri_idx as usize].geo_normal_epdf[3] = pdf_area;
            emissive_entries.push(EmissiveEntryGpu {
                tri_idx,
                cdf: (running / emissive_total_w) as f32,
                area,
                _pad: 0.0,
            });
        }
        if let Some(last) = emissive_entries.last_mut() {
            last.cdf = 1.0;
        }
    } else {
        emissive_entries.push(EmissiveEntryGpu::zeroed());
    }

    // Build BLAS + TLAS
    let blas_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-refpt-blas-vb"),
        contents: cast_slice(&blas_positions),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::BLAS_INPUT,
    });
    let blas_ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-refpt-blas-ib"),
        contents: cast_slice(&blas_indices),
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::BLAS_INPUT,
    });
    let geom_flags = if has_alpha_masked {
        wgpu::AccelerationStructureGeometryFlags::empty()
    } else {
        wgpu::AccelerationStructureGeometryFlags::OPAQUE
    };
    let size_desc = wgpu::BlasTriangleGeometrySizeDescriptor {
        vertex_format: wgpu::VertexFormat::Float32x3,
        vertex_count: blas_positions.len() as u32,
        index_format: Some(wgpu::IndexFormat::Uint32),
        index_count: Some(blas_indices.len() as u32),
        flags: geom_flags,
    };
    let blas = device.create_blas(
        &wgpu::CreateBlasDescriptor {
            label: Some("aether-refpt-blas"),
            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        },
        wgpu::BlasGeometrySizeDescriptors::Triangles {
            descriptors: vec![size_desc.clone()],
        },
    );
    let mut tlas = device.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("aether-refpt-tlas"),
        max_instances: 1,
        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
    });
    tlas[0] = Some(wgpu::TlasInstance::new(
        &blas,
        [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        0,
        0xff,
    ));
    {
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-refpt-as-build"),
        });
        enc.build_acceleration_structures(
            [&wgpu::BlasBuildEntry {
                blas: &blas,
                geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                    wgpu::BlasTriangleGeometry {
                        size: &size_desc,
                        vertex_buffer: &blas_vb,
                        first_vertex: 0,
                        vertex_stride: 12,
                        index_buffer: Some(&blas_ib),
                        first_index: Some(0),
                        transform_buffer: None,
                        transform_buffer_offset: None,
                    },
                ]),
            }],
            [&tlas],
        );
        queue.submit([enc.finish()]);
    }

    // 4. Build Environment Panorama & 2D CDF buffers
    let (
        env_flags,
        env_sky_rgb,
        env_ground_rgb,
        env_intensity,
        env_yaw_cos,
        env_yaw_sin,
        pano_w,
        pano_h,
        pano_data,
        marginal_cdf,
        cond_cdf,
        env_total_w,
    ) = match &scene.env {
        ReferenceEnv::Uniform(rgb) => (
            8u32,
            *rgb,
            *rgb,
            1.0_f32,
            1.0_f32,
            0.0_f32,
            1u32,
            1u32,
            vec![[rgb[0], rgb[1], rgb[2], 1.0]],
            vec![1.0_f32],
            vec![1.0_f32],
            0.0_f32,
        ),
        ReferenceEnv::SkyGradient {
            sky,
            ground,
            intensity,
        } => (
            0u32,
            *sky,
            *ground,
            *intensity,
            1.0_f32,
            0.0_f32,
            1u32,
            1u32,
            vec![[0.0; 4]],
            vec![1.0_f32],
            vec![1.0_f32],
            0.0_f32,
        ),
        ReferenceEnv::Panorama {
            width: pw,
            height: ph,
            rgb,
            intensity,
            yaw_deg,
        } => {
            let pw = (*pw).max(1);
            let ph = (*ph).max(1);
            let mut pano_vec = Vec::with_capacity((pw * ph) as usize);
            let mut marg = vec![0.0_f32; ph as usize];
            let mut cond = vec![0.0_f32; (pw * ph) as usize];
            let mut total = 0.0_f64;

            for y in 0..ph {
                let theta = (y as f32 + 0.5) / ph as f32 * std::f32::consts::PI;
                let sin_t = theta.sin().max(1.0e-5);
                let mut row_sum = 0.0_f64;
                for x in 0..pw {
                    let c = rgb[(y * pw + x) as usize];
                    pano_vec.push([c[0].max(0.0), c[1].max(0.0), c[2].max(0.0), 1.0]);
                    let lum = (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).max(1.0e-5);
                    row_sum += (lum * sin_t) as f64;
                    cond[(y * pw + x) as usize] = row_sum as f32;
                }
                if row_sum > 0.0 {
                    for x in 0..pw {
                        cond[(y * pw + x) as usize] =
                            (cond[(y * pw + x) as usize] as f64 / row_sum) as f32;
                    }
                    cond[(y * pw + pw - 1) as usize] = 1.0;
                }
                total += row_sum;
                marg[y as usize] = total as f32;
            }
            if total > 0.0 {
                for y in 0..ph {
                    marg[y as usize] = (marg[y as usize] as f64 / total) as f32;
                }
                marg[(ph - 1) as usize] = 1.0;
            }
            let (sin_y, cos_y) = yaw_deg.rem_euclid(360.0).to_radians().sin_cos();
            (
                4u32,
                [0.0; 3],
                [0.0; 3],
                *intensity,
                cos_y,
                sin_y,
                pw,
                ph,
                pano_vec,
                marg,
                cond,
                total as f32,
            )
        }
    };

    // 5. Upload storage buffers
    let vert_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-refpt-verts"),
        contents: cast_slice(&gpu_verts),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let tri_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-refpt-tris"),
        contents: cast_slice(&gpu_tris),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let mat_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-refpt-mats"),
        contents: cast_slice(&gpu_materials),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let mut pl_block = RefPointLightBlockGpu::zeroed();
    for (dst, p) in pl_block
        .lights
        .iter_mut()
        .zip(scene.point_lights.iter().take(MAX_REF_POINT_LIGHTS))
    {
        *dst = RefPointLightGpu {
            position_radius: [
                p.position[0],
                p.position[1],
                p.position[2],
                p.radius.max(0.05),
            ],
            color_intensity: [
                p.color[0].max(0.0),
                p.color[1].max(0.0),
                p.color[2].max(0.0),
                p.intensity.max(0.0),
            ],
            direction_cone: [
                p.direction[0],
                p.direction[1],
                p.direction[2],
                p.outer_cone_cos,
            ],
        };
    }
    let pl_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-refpt-pl"),
        contents: bytes_of(&pl_block),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let em_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-refpt-emissive"),
        contents: cast_slice(&emissive_entries),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let accum_bytes = (width as u64) * (height as u64) * 16;
    let accum_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("aether-refpt-accum"),
        size: accum_bytes,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("aether-refpt-readback"),
        size: accum_bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let env_pano_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-refpt-env-pano"),
        contents: cast_slice(&pano_data),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let mut combined_cdf = Vec::with_capacity(marginal_cdf.len() + cond_cdf.len());
    combined_cdf.extend_from_slice(&marginal_cdf);
    combined_cdf.extend_from_slice(&cond_cdf);
    let env_cdf_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-refpt-env-cdf"),
        contents: cast_slice(&combined_cdf),
        usage: wgpu::BufferUsages::STORAGE,
    });

    let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("aether-refpt-uniforms"),
        size: std::mem::size_of::<RefUniforms>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    // 6. Create bind group layouts and compute pipeline
    let ro_storage = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let bgl0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("aether-refpt-bgl0"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::AccelerationStructure {
                    vertex_return: false,
                },
                count: None,
            },
            ro_storage(2),
            ro_storage(3),
            ro_storage(4),
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            ro_storage(6),
            wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let tex2d = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    let bgl1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("aether-refpt-bgl1"),
        entries: &[
            tex2d(0),
            tex2d(1),
            tex2d(2),
            tex2d(3),
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            ro_storage(5),
        ],
    });
    let bgl2 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("aether-refpt-bgl2"),
        entries: &[ro_storage(0), ro_storage(1)],
    });

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("aether-refpt-wgsl"),
        source: wgpu::ShaderSource::Wgsl(REFERENCE_PT_WGSL.into()),
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("aether-refpt-pl"),
        bind_group_layouts: &[Some(&bgl0), Some(&bgl1), Some(&bgl2)],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
        label: Some("aether-refpt-pipeline"),
        layout: Some(&pl),
        module: &shader,
        entry_point: Some("cs_reference_pt"),
        compilation_options: Default::default(),
        cache: None,
    });

    let bg0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-refpt-bg0"),
        layout: &bgl0,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: tlas.as_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: vert_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: tri_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: mat_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: pl_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: em_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: accum_buf.as_entire_binding(),
            },
        ],
    });
    let bg1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-refpt-bg1"),
        layout: &bgl1,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&base_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&mr_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&em_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&norm_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(&atlas_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: lut_buf.as_entire_binding(),
            },
        ],
    });
    let bg2 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-refpt-bg2"),
        layout: &bgl2,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: env_pano_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: env_cdf_buf.as_entire_binding(),
            },
        ],
    });

    // 7. Progressive batched dispatch (avoids Windows GPU TDR timeout at high SPP)
    let (vp, eye) = scene.camera.view_proj(width as f32 / height as f32);
    let inv_vp = vp.inverse();
    let (bg_flag, bg_clear) = match scene.background {
        ReferenceBackground::Environment => (0u32, [0.0; 3]),
        ReferenceBackground::SolidClear(rgb) => (2u32, rgb),
    };
    let flags = u32::from(has_alpha_masked) | bg_flag | env_flags;
    let sun_dir = Vec3::from_array(scene.sun.direction)
        .try_normalize()
        .unwrap_or(Vec3::Y);

    let wg_x = width.div_ceil(8);
    let wg_y = height.div_ceil(8);

    let mut done_spp = 0u32;
    while done_spp < total_spp {
        let count = (total_spp - done_spp).min(batch_size);
        let uniforms = RefUniforms {
            inv_view_proj: inv_vp.to_cols_array_2d(),
            camera_pos_pad: [eye.x, eye.y, eye.z, 1.0],
            dims_batch: [width, height, done_spp, count],
            params: [cfg.max_bounces.max(1), cfg.seed, flags, emissive_count],
            bg_clear_env_int: [bg_clear[0], bg_clear[1], bg_clear[2], env_intensity],
            env_sky_cos: [env_sky_rgb[0], env_sky_rgb[1], env_sky_rgb[2], env_yaw_cos],
            env_ground_sin: [
                env_ground_rgb[0],
                env_ground_rgb[1],
                env_ground_rgb[2],
                env_yaw_sin,
            ],
            sun_dir_int: [sun_dir.x, sun_dir.y, sun_dir.z, scene.sun.intensity],
            sun_color_sin2: [
                scene.sun.color[0],
                scene.sun.color[1],
                scene.sun.color[2],
                scene.sun.half_angle_sin_sq,
            ],
            counts: [pano_w, pano_h, scene.point_lights.len() as u32, 0],
            cdf_totals: [emissive_total_w as f32, env_total_w, 0.0, 0.0],
        };
        queue.write_buffer(&uniform_buf, 0, bytes_of(&uniforms));

        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-refpt-batch"),
        });
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bg0, &[]);
            pass.set_bind_group(1, &bg1, &[]);
            pass.set_bind_group(2, &bg2, &[]);
            pass.dispatch_workgroups(wg_x, wg_y, 1);
        }
        queue.submit([enc.finish()]);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        done_spp += count;
    }

    // 8. Copy full 32-bit float accumulation buffer back to CPU
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("aether-refpt-readback-copy"),
    });
    enc.copy_buffer_to_buffer(&accum_buf, 0, &readback_buf, 0, accum_bytes);
    queue.submit([enc.finish()]);

    let slice = readback_buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| RenderError::MapAsync(e.to_string()))?;
    rx.recv()
        .map_err(|e| RenderError::MapAsync(e.to_string()))?
        .map_err(|e| RenderError::MapAsync(e.to_string()))?;

    let mapped = slice
        .get_mapped_range()
        .map_err(|e| RenderError::MapAsync(e.to_string()))?;
    let raw_sums: &[[f32; 4]] = cast_slice(&mapped);

    let pixel_count = (width as usize) * (height as usize);
    let mut linear_rgba32f = Vec::with_capacity(pixel_count);
    let mut srgb_rgba8 = Vec::with_capacity(pixel_count * 4);

    let bg_solid_rgb = match scene.background {
        ReferenceBackground::SolidClear(c) => Some(c),
        ReferenceBackground::Environment => None,
    };

    for sum in raw_sums.iter().take(pixel_count) {
        let (lin, mapped_rgb) = if let Some(bg_rgb) = bg_solid_rgb {
            let total = (total_spp as f32).max(1.0);
            let bg_misses = sum[3].clamp(0.0, total);
            let scene_hits = (total - bg_misses).max(0.0);
            let bg_frac = bg_misses / total;
            let scene_lin = if scene_hits > 0.5 {
                [
                    sum[0] / scene_hits,
                    sum[1] / scene_hits,
                    sum[2] / scene_hits,
                ]
            } else {
                [0.0; 3]
            };
            let lin = [
                scene_lin[0] * (1.0 - bg_frac) + bg_rgb[0] * bg_frac,
                scene_lin[1] * (1.0 - bg_frac) + bg_rgb[1] * bg_frac,
                scene_lin[2] * (1.0 - bg_frac) + bg_rgb[2] * bg_frac,
            ];
            let mapped_scene = apply_tone_map(scene_lin, cfg.tone_map, cfg.exposure);
            let mapped = [
                mapped_scene[0] * (1.0 - bg_frac) + bg_rgb[0] * bg_frac,
                mapped_scene[1] * (1.0 - bg_frac) + bg_rgb[1] * bg_frac,
                mapped_scene[2] * (1.0 - bg_frac) + bg_rgb[2] * bg_frac,
            ];
            (lin, mapped)
        } else {
            let denom = sum[3].max(1.0);
            let lin = [sum[0] / denom, sum[1] / denom, sum[2] / denom];
            let mapped = apply_tone_map(lin, cfg.tone_map, cfg.exposure);
            (lin, mapped)
        };
        linear_rgba32f.push([lin[0], lin[1], lin[2], 1.0]);
        srgb_rgba8.push(linear_to_srgb_u8(mapped_rgb[0]));
        srgb_rgba8.push(linear_to_srgb_u8(mapped_rgb[1]));
        srgb_rgba8.push(linear_to_srgb_u8(mapped_rgb[2]));
        srgb_rgba8.push(255);
    }

    drop(mapped);
    readback_buf.unmap();

    let render_ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok(ReferencePtOutput {
        width,
        height,
        linear_rgba32f,
        srgb_rgba8,
        stats: ReferencePtStats {
            width,
            height,
            spp: total_spp,
            max_bounces: cfg.max_bounces.max(1),
            seed: cfg.seed,
            render_ms,
            triangles: (scene.indices.len() / 3) as u32,
            emissive_triangles: emissive_count,
            gpu_name: adapter_info.name.clone(),
            backend: format!("{:?}", adapter_info.backend),
        },
    })
}

/// Standalone hardware-RT device opener for automated tests and offline tools.
pub fn open_rt_device_for_reference(
    backends: wgpu::Backends,
) -> Result<(wgpu::Device, wgpu::Queue, wgpu::AdapterInfo), RenderError> {
    let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(backends));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .map_err(|_| RenderError::NoAdapter)?;

    let req = wgpu::Features::EXPERIMENTAL_RAY_QUERY;
    if !adapter.features().contains(req) {
        return Err(RenderError::NoAdapter);
    }
    let info = adapter.get_info();
    let limits = wgpu::Limits {
        max_storage_buffer_binding_size: adapter
            .limits()
            .max_storage_buffer_binding_size
            .min(512 * 1024 * 1024),
        max_buffer_size: adapter.limits().max_buffer_size.min(512 * 1024 * 1024),
        ..wgpu::Limits::default().using_minimum_supported_acceleration_structure_values()
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("aether-refpt-device"),
        required_features: req,
        required_limits: limits,
        experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))
    .map_err(|e| RenderError::RequestDevice(e.to_string()))?;

    Ok((device, queue, info))
}

/// Standalone render helper (creates an RT device and renders the scene).
pub fn render_reference_scene_standalone(
    scene: &ReferencePtScene,
    cfg: &ReferencePtConfig,
    backends: wgpu::Backends,
) -> Result<ReferencePtOutput, RenderError> {
    let (device, queue, info) = open_rt_device_for_reference(backends)?;
    render_reference_scene_on_device(&device, &queue, &info, scene, cfg)
}
