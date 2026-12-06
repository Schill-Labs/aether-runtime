//! Lean metallic-roughness PBR + EnvRadiance IBL + GPU instancing.
//!
//! Cook–Torrance GGX + directional light + analytical image-based lighting.
//! MirrorDepth SSR / BounceField are fullscreen post (see `post.rs`).
//! No Lumen / Nanite / hardware RT (AE-34 owns raytracing axis).

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

pub const MAX_INSTANCES: u32 = 16384;

/// Capacity the per-instance buffers start at.
pub(crate) const INITIAL_INSTANCES: u32 = 1024;

/// Capacity a per-instance buffer grows to so that `needed` entries fit: the next power of two,
/// capped at [`MAX_INSTANCES`] (callers never need more).
pub(crate) fn grown_capacity(needed: u32) -> u32 {
    needed.next_power_of_two().min(MAX_INSTANCES).max(needed)
}
pub const MAX_POINT_LIGHTS: usize = 128;

/// Dynamic local point or spot light with smooth windowed inverse-square attenuation and optional HW RT shadow ray.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointLight {
    pub position: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
    pub radius: f32,
    pub cast_shadows: bool,
    /// Normalized world-space spot cone direction (ignored when `outer_cone_cos <= -1.0`).
    pub direction: [f32; 3],
    /// Cosine of outer spot cone half-angle (`<= -1.0` = omnidirectional point light).
    pub outer_cone_cos: f32,
}

impl Default for PointLight {
    fn default() -> Self {
        Self {
            position: [0.0, 2.0, 0.0],
            color: [1.0, 0.85, 0.65],
            intensity: 8.0,
            radius: 12.0,
            cast_shadows: false,
            direction: [0.0, -1.0, 0.0],
            outer_cone_cos: -2.0,
        }
    }
}

impl PointLight {
    pub fn point(position: [f32; 3], color: [f32; 3], intensity: f32, radius: f32, cast_shadows: bool) -> Self {
        Self {
            position,
            color,
            intensity,
            radius,
            cast_shadows,
            direction: [0.0, -1.0, 0.0],
            outer_cone_cos: -2.0,
        }
    }

    pub fn spot(
        position: [f32; 3],
        direction: [f32; 3],
        outer_cone_deg: f32,
        color: [f32; 3],
        intensity: f32,
        radius: f32,
        cast_shadows: bool,
    ) -> Self {
        let d = Vec3::from_array(direction)
            .try_normalize()
            .unwrap_or(Vec3::NEG_Y);
        Self {
            position,
            color,
            intensity,
            radius,
            cast_shadows,
            direction: d.to_array(),
            outer_cone_cos: outer_cone_deg.clamp(1.0, 89.0).to_radians().cos(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct PointLightGpu {
    pub position_radius: [f32; 4],
    pub color_intensity: [f32; 4],
    /// xyz = normalized spot direction, w = outer_cone_cos (<= -1.0 for omnidirectional point light).
    pub direction_cone: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct PointLightBlockGpu {
    /// x = active count (0..=128), y = shadow_caster_count, zw = reserved.
    pub count_flags: [u32; 4],
    /// 128-bit shadow-caster bitmask across 4 u32 words.
    pub shadow_mask: [u32; 4],
    pub lights: [PointLightGpu; MAX_POINT_LIGHTS],
}

impl PointLightBlockGpu {
    pub fn from_slice(lights: &[PointLight]) -> Self {
        let mut block = Self::zeroed();
        let count = lights.len().min(MAX_POINT_LIGHTS);
        let mut shadow_count = 0u32;
        for (i, light) in lights.iter().take(count).enumerate() {
            let dir = Vec3::from_array(light.direction)
                .try_normalize()
                .unwrap_or(Vec3::NEG_Y);
            block.lights[i] = PointLightGpu {
                position_radius: [
                    light.position[0],
                    light.position[1],
                    light.position[2],
                    light.radius.max(0.05),
                ],
                color_intensity: [
                    light.color[0].max(0.0),
                    light.color[1].max(0.0),
                    light.color[2].max(0.0),
                    light.intensity.max(0.0),
                ],
                direction_cone: [dir.x, dir.y, dir.z, light.outer_cone_cos],
            };
            if light.cast_shadows {
                block.shadow_mask[i / 32] |= 1u32 << (i % 32);
                shadow_count += 1;
            }
        }
        block.count_flags = [count as u32, shadow_count, 0, 0];
        block
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct DrawVertex {
    pub vertex: Vertex,
    pub uv: [f32; 2],
    pub tangent: [f32; 4],
}

impl From<Vertex> for DrawVertex {
    fn from(vertex: Vertex) -> Self {
        Self { vertex, uv: [0.0; 2], tangent: [0.0; 4] }
    }
}

/// CPU-side instance — converted to a model matrix + MR params on upload.
#[derive(Clone, Copy, Debug)]
pub struct MeshInstance {
    pub position: [f32; 3],
    pub scale: f32,
    pub yaw: f32,
    pub albedo: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
}

impl MeshInstance {
    pub fn metal_cube(pos: [f32; 3], scale: f32, albedo: [f32; 3]) -> Self {
        Self {
            position: pos,
            scale,
            yaw: 0.0,
            albedo,
            metallic: 0.85,
            roughness: 0.25,
        }
    }

    pub fn dielectric(pos: [f32; 3], scale: f32, albedo: [f32; 3], roughness: f32) -> Self {
        Self {
            position: pos,
            scale,
            yaw: 0.0,
            albedo,
            metallic: 0.0,
            roughness,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct InstanceGpu {
    pub model: [[f32; 4]; 4],
    /// rgb + metallic
    pub albedo_metallic: [f32; 4],
    /// roughness + pad
    pub roughness_pad: [f32; 4],
}

impl From<&MeshInstance> for InstanceGpu {
    fn from(i: &MeshInstance) -> Self {
        let t = Mat4::from_translation(Vec3::from_array(i.position))
            * Mat4::from_rotation_y(i.yaw)
            * Mat4::from_scale(Vec3::splat(i.scale));
        Self {
            model: t.to_cols_array_2d(),
            albedo_metallic: [i.albedo[0], i.albedo[1], i.albedo[2], i.metallic],
            roughness_pad: [i.roughness, 0.0, 0.0, 0.0],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
    pub fovy_deg: f32,
    pub znear: f32,
    pub zfar: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            eye: [6.0, 5.0, 8.0],
            target: [0.0, 0.5, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 45.0,
            znear: 0.1,
            zfar: 200.0,
        }
    }
}

impl Camera {
    pub fn view_proj(&self, aspect: f32) -> (Mat4, Vec3) {
        #[allow(deprecated)]
        let view = Mat4::look_at_rh(
            Vec3::from_array(self.eye),
            Vec3::from_array(self.target),
            Vec3::from_array(self.up),
        );
        #[allow(deprecated)]
        let proj = Mat4::perspective_rh(self.fovy_deg.to_radians(), aspect, self.znear, self.zfar);
        (proj * view, Vec3::from_array(self.eye))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Light {
    /// Direction toward the light (world space, will be normalized).
    pub direction: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            direction: [0.4, 0.85, 0.35],
            color: [1.0, 0.97, 0.92],
            intensity: 2.5,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct FrameUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
    pub light_dir: [f32; 4],
    pub light_color: [f32; 4],
    /// xyz = sky zenith color, w = ibl intensity
    pub ibl_sky: [f32; 4],
    /// xyz = ground / horizon color, w = ray-traced HDR diffuse visibility
    pub ibl_ground: [f32; 4],
    /// xy = panorama yaw cosine/sine, z = max reflection LOD, w = HDR enabled.
    pub environment: [f32; 4],
    pub previous_view_proj: [[f32; 4]; 4],
    /// xy = render extent, zw = current jitter in render pixels.
    pub viewport_jitter: [f32; 4],
    /// x = skylight ray count (0 = off), y = reflection ray count (0 = off), z = temporal RT phase (0 = static), w = reserved.
    pub rt_params: [f32; 4],
    /// x = sim_time_s, y = surface_wetness (0..1), z = snow_coverage (0..1), w = wind_strength (0..2).
    pub weather_params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct WeatherUniformsGpu {
    /// x = time_sec, y = rain_intensity, z = wetness, w = puddle_coverage
    pub rain_wet_puddle: [f32; 4],
    /// x = snow_accumulation, y = snow_height_min, z = wind_strength, w = gust_strength
    pub snow_wind_gust: [f32; 4],
    /// xy = wind_direction_xz, z = ripple_scale, w = draw_wind_weight_count as f32
    pub wind_dir_ripple_count: [f32; 4],
    /// x = prev_time_sec, y = prev_wind_strength, zw = prev_wind_direction_xz
    pub prev_wind: [f32; 4],
    /// x = prev_gust_strength, yzw = reserved
    pub prev_extra: [f32; 4],
}

/// Unit cube (−0.5…0.5) with flat face normals. 36 verts (no index buffer — lean).
pub fn unit_cube() -> Vec<Vertex> {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [0.0, 0.0, 1.0],
            [
                [-0.5, -0.5, 0.5],
                [0.5, -0.5, 0.5],
                [0.5, 0.5, 0.5],
                [-0.5, 0.5, 0.5],
            ],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [0.5, -0.5, -0.5],
                [-0.5, -0.5, -0.5],
                [-0.5, 0.5, -0.5],
                [0.5, 0.5, -0.5],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [
                [-0.5, 0.5, 0.5],
                [0.5, 0.5, 0.5],
                [0.5, 0.5, -0.5],
                [-0.5, 0.5, -0.5],
            ],
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [-0.5, -0.5, -0.5],
                [0.5, -0.5, -0.5],
                [0.5, -0.5, 0.5],
                [-0.5, -0.5, 0.5],
            ],
        ),
        (
            [1.0, 0.0, 0.0],
            [
                [0.5, -0.5, 0.5],
                [0.5, -0.5, -0.5],
                [0.5, 0.5, -0.5],
                [0.5, 0.5, 0.5],
            ],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [-0.5, -0.5, -0.5],
                [-0.5, -0.5, 0.5],
                [-0.5, 0.5, 0.5],
                [-0.5, 0.5, -0.5],
            ],
        ),
    ];
    let mut out = Vec::with_capacity(36);
    for (n, q) in faces {
        let tris = [[0, 1, 2], [0, 2, 3]];
        for t in tris {
            for &i in &t {
                out.push(Vertex {
                    position: q[i],
                    normal: n,
                });
            }
        }
    }
    out
}

/// Large ground plane for MirrorDepth SSR (Y-up, centered at origin).
pub fn ground_plane(half_extent: f32) -> Vec<Vertex> {
    let h = half_extent;
    let n = [0.0, 1.0, 0.0];
    let q = [[-h, 0.0, -h], [h, 0.0, -h], [h, 0.0, h], [-h, 0.0, h]];
    let mut out = Vec::with_capacity(6);
    for t in [[0usize, 2, 1], [0, 3, 2]] {
        for &i in &t {
            out.push(Vertex {
                position: q[i],
                normal: n,
            });
        }
    }
    out
}

#[cfg(test)]
#[test]
fn ground_plane_is_front_facing_from_above() {
    let vertices = ground_plane(18.0);
    for triangle in vertices.as_chunks::<3>().0 {
        let a = Vec3::from_array(triangle[0].position);
        let b = Vec3::from_array(triangle[1].position);
        let c = Vec3::from_array(triangle[2].position);
        assert!((b - a).cross(c - a).dot(Vec3::Y) > 0.0);
    }
}

/// Neon-yard style grid for benches / smoke (N cubes).
pub fn neon_grid(count: u32) -> Vec<MeshInstance> {
    let n = count.max(1);
    let side = (n as f32).sqrt().ceil() as u32;
    let mut out = Vec::with_capacity(n as usize);
    let palette = [
        [0.15, 0.85, 0.65],
        [0.9, 0.35, 0.2],
        [0.85, 0.75, 0.2],
        [0.35, 0.45, 0.95],
        [0.75, 0.75, 0.8],
    ];
    for i in 0..n {
        let x = (i % side) as f32 - side as f32 * 0.5;
        let z = (i / side) as f32 - side as f32 * 0.5;
        let c = palette[(i as usize) % palette.len()];
        let metallic = if i % 3 == 0 { 0.9 } else { 0.05 };
        let roughness = if metallic > 0.5 { 0.2 } else { 0.45 };
        out.push(MeshInstance {
            position: [x * 1.4, 0.5, z * 1.4],
            scale: 0.7,
            yaw: (i as f32) * 0.17,
            albedo: c,
            metallic,
            roughness,
        });
    }
    out
}

/// Reflection probe scene: glossy floor + metal/dielectric cubes for capture gates.
pub fn reflection_scene() -> Vec<MeshInstance> {
    let mut out = vec![
        // Glossy floor tile (drawn as flat cube) — MirrorDepth target
        MeshInstance {
            position: [0.0, -0.05, 0.0],
            scale: 14.0,
            yaw: 0.0,
            albedo: [0.12, 0.13, 0.15],
            metallic: 0.92,
            roughness: 0.08,
        },
    ];
    // Scale Y down for floor slab
    out[0].scale = 1.0; // will use ground mesh separately; keep accent cubes:
    out.clear();
    let accents = [
        ([0.0, 0.6, 0.0], [0.95, 0.55, 0.15], 0.95, 0.12, 1.1),
        ([-2.2, 0.55, 1.4], [0.2, 0.85, 0.75], 0.05, 0.35, 1.0),
        ([2.4, 0.7, -1.0], [0.85, 0.2, 0.35], 0.8, 0.18, 1.2),
        ([-1.0, 0.45, -2.5], [0.7, 0.75, 0.9], 0.9, 0.15, 0.9),
        ([1.6, 0.5, 2.2], [0.95, 0.9, 0.35], 0.1, 0.4, 0.95),
        ([0.5, 1.4, -0.5], [0.4, 0.55, 1.0], 0.85, 0.2, 0.7),
    ];
    for (pos, albedo, metallic, roughness, scale) in accents {
        out.push(MeshInstance {
            position: pos,
            scale,
            yaw: pos[0] * 0.3 + pos[2] * 0.1,
            albedo,
            metallic,
            roughness,
        });
    }
    out
}

pub const PBR_WGSL: &str = r#"
struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ibl_sky: vec4<f32>,
    ibl_ground: vec4<f32>,
    environment: vec4<f32>,
    previous_view_proj: mat4x4<f32>,
    viewport_jitter: vec4<f32>,
    rt_params: vec4<f32>,
    weather_params: vec4<f32>,
};

struct MaterialUniforms {
    normal_alpha: vec4<f32>,
    sss_color_strength: vec4<f32>,
    coat_ior_aniso: vec4<f32>,
    hair_params: vec4<f32>,
    water_params: vec4<f32>,
};

struct PointLightGpu {
    position_radius: vec4<f32>,
    color_intensity: vec4<f32>,
    direction_cone: vec4<f32>,
};

struct PointLightBlock {
    count_flags: vec4<u32>,
    shadow_mask: vec4<u32>,
    lights: array<PointLightGpu, 128>,
};

struct WeatherUniformsGpu {
    rain_wet_puddle: vec4<f32>,
    snow_wind_gust: vec4<f32>,
    wind_dir_ripple_count: vec4<f32>,
    prev_wind: vec4<f32>,
    prev_extra: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var<uniform> point_lights: PointLightBlock;
@group(0) @binding(2) var<uniform> weather_state: WeatherUniformsGpu;
@group(0) @binding(3) var<storage, read> draw_wind_weights: array<f32>;
@group(1) @binding(0) var base_color_map: texture_2d<f32>;
@group(1) @binding(1) var material_sampler: sampler;
@group(1) @binding(2) var metallic_roughness_map: texture_2d<f32>;
@group(1) @binding(3) var emissive_map: texture_2d<f32>;
@group(1) @binding(4) var normal_map: texture_2d<f32>;
@group(1) @binding(5) var<uniform> mat_params: MaterialUniforms;
struct EnvLightGpu {
    dir_sin_half: vec4<f32>,
    flux_pad: vec4<f32>,
};

struct EnvLightBlock {
    count_pad: vec4<u32>,
    lights: array<EnvLightGpu, 8>,
};

@group(2) @binding(0) var environment_diffuse: texture_cube<f32>;
@group(2) @binding(1) var environment_reflection: texture_cube<f32>;
@group(2) @binding(2) var environment_sampler: sampler;
@group(2) @binding(3) var brdf_lut: texture_2d<f32>;
@group(2) @binding(4) var brdf_sampler: sampler;
@group(2) @binding(5) var<uniform> env_lights: EnvLightBlock;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) i_model0: vec4<f32>,
    @location(3) i_model1: vec4<f32>,
    @location(4) i_model2: vec4<f32>,
    @location(5) i_model3: vec4<f32>,
    @location(6) albedo_metallic: vec4<f32>,
    @location(7) roughness_pad: vec4<f32>,
    @location(13) uv: vec2<f32>,
    @location(14) tangent: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) albedo_metallic: vec4<f32>,
    @location(3) roughness: f32,
    @location(4) previous_clip: vec4<f32>,
    @location(5) @interpolate(flat) history_valid: f32,
    @location(6) @interpolate(flat) emission: vec3<f32>,
    @location(7) uv: vec2<f32>,
    @location(8) tangent: vec3<f32>,
    @location(9) @interpolate(flat) tangent_sign: f32,
};

struct PriorIn {
    @location(8) model0: vec4<f32>,
    @location(9) model1: vec4<f32>,
    @location(10) model2: vec4<f32>,
    @location(11) model3: vec4<f32>,
    @location(12) valid: f32,
};

struct FsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
};

struct TemporalOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
};

struct RestirFsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) albedo_metallic: vec4<f32>,
};

struct RestirTemporalOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
    @location(4) albedo_metallic: vec4<f32>,
};

struct ShadeCoreOut {
    color: vec4<f32>,
    aux: vec4<f32>,
    hdr: vec4<f32>,
    motion: vec2<f32>,
    albedo_metallic: vec4<f32>,
};

fn get_draw_wind_weight(instance_idx: u32) -> f32 {
    let count = u32(max(weather_state.wind_dir_ripple_count.w, 0.0));
    if instance_idx >= count {
        return 0.0;
    }
    return draw_wind_weights[instance_idx];
}

fn displace_foliage_vertex(
    local_pos: vec3<f32>,
    model: mat4x4<f32>,
    instance_idx: u32,
    time_sec: f32,
    wind_strength: f32,
    wind_dir_xz: vec2<f32>,
    gust_strength: f32,
) -> vec3<f32> {
    let world_rest = (model * vec4<f32>(local_pos, 1.0)).xyz;
    let w_foliage = get_draw_wind_weight(instance_idx);
    if w_foliage <= 0.001 || (wind_strength <= 0.001 && gust_strength <= 0.001) {
        return world_rest;
    }
    let dir_len = length(wind_dir_xz);
    let wdir = select(vec2<f32>(1.0, 0.0), wind_dir_xz / dir_len, dir_len > 1.0e-4);
    let h_norm = clamp(local_pos.y * 0.5, 0.0, 2.0);
    let bend_mask = h_norm * h_norm;
    let phase = dot(world_rest.xz, vec2<f32>(0.73, 1.19)) + f32(instance_idx) * 1.7;
    let gust = 1.0 + gust_strength * (0.5 + 0.5 * sin(time_sec * 1.35 + dot(world_rest.xz, wdir * 0.35)));
    let sway = (sin(time_sec * 1.9 + phase) * 0.65 + sin(time_sec * 3.7 + phase * 1.4) * 0.35)
        * wind_strength * gust * 0.14 * bend_mask * w_foliage;
    let flutter_phase = time_sec * 9.5 + dot(local_pos * 3.1 + world_rest, vec3<f32>(7.3, 5.1, 6.7));
    let flutter = vec3<f32>(
        sin(flutter_phase) * wdir.x,
        cos(flutter_phase * 1.17) * 0.35,
        sin(flutter_phase * 0.93) * wdir.y,
    ) * (0.022 * wind_strength * clamp(h_norm, 0.0, 1.0) * w_foliage);
    let disp = vec3<f32>(wdir.x * sway, -abs(sway) * 0.12, wdir.y * sway) + flutter;
    return world_rest + disp;
}

fn vertex(in: VsIn, instance_idx: u32) -> VsOut {
    let model = mat4x4<f32>(in.i_model0, in.i_model1, in.i_model2, in.i_model3);
    let world_xyz = displace_foliage_vertex(
        in.position,
        model,
        instance_idx,
        weather_state.rain_wet_puddle.x,
        weather_state.snow_wind_gust.z,
        weather_state.wind_dir_ripple_count.xy,
        weather_state.snow_wind_gust.w,
    );
    let world = vec4<f32>(world_xyz, 1.0);
    var out: VsOut;
    out.clip = frame.view_proj * world;
    out.world_pos = world.xyz;
    out.normal = normalize((model * vec4<f32>(in.normal, 0.0)).xyz);
    out.albedo_metallic = in.albedo_metallic;
    out.uv = in.uv;
    out.tangent = (model * vec4<f32>(in.tangent.xyz, 0.0)).xyz;
    out.tangent_sign = in.tangent.w;
    if in.tangent.w != 0.0 {
        let handedness = dot(cross(in.i_model0.xyz, in.i_model1.xyz), in.i_model2.xyz);
        out.tangent_sign *= sign(handedness);
    }
    out.roughness = in.roughness_pad.x;
    out.emission = in.roughness_pad.yzw;
    out.previous_clip = vec4<f32>(0.0);
    out.history_valid = 0.0;
    return out;
}

@vertex
fn vs_main(in: VsIn, @builtin(instance_index) instance_idx: u32) -> VsOut {
    return vertex(in, instance_idx);
}

@vertex
fn vs_temporal(in: VsIn, prior: PriorIn, @builtin(instance_index) instance_idx: u32) -> VsOut {
    var out = vertex(in, instance_idx);
    let model = mat4x4<f32>(prior.model0, prior.model1, prior.model2, prior.model3);
    let prev_world_xyz = displace_foliage_vertex(
        in.position,
        model,
        instance_idx,
        weather_state.prev_wind.x,
        weather_state.prev_wind.y,
        weather_state.prev_wind.zw,
        weather_state.prev_extra.x,
    );
    out.previous_clip = frame.previous_view_proj * vec4<f32>(prev_world_xyz, 1.0);
    out.history_valid = prior.valid;
    return out;
}

struct DepthVsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_depth(in: VsIn, @builtin(instance_index) instance_idx: u32) -> DepthVsOut {
    let model = mat4x4<f32>(in.i_model0, in.i_model1, in.i_model2, in.i_model3);
    let world_xyz = displace_foliage_vertex(
        in.position,
        model,
        instance_idx,
        weather_state.rain_wet_puddle.x,
        weather_state.snow_wind_gust.z,
        weather_state.wind_dir_ripple_count.xy,
        weather_state.snow_wind_gust.w,
    );
    var out: DepthVsOut;
    out.clip = frame.view_proj * vec4<f32>(world_xyz, 1.0);
    out.uv = in.uv;
    return out;
}

@fragment
fn fs_depth_mask(in: DepthVsOut) {
    let alpha = textureSample(base_color_map, material_sampler, in.uv).a;
    if mat_params.normal_alpha.y > 0.0 && alpha < mat_params.normal_alpha.y {
        discard;
    }
}

const PI: f32 = 3.14159265359;

fn D_GGX(NoH: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let d = (NoH * a2 - NoH) * NoH + 1.0;
    return a2 / (PI * d * d + 1e-7);
}

fn G_SchlickGGX(NoV: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) / 8.0;
    return NoV / (NoV * (1.0 - k) + k + 1e-7);
}

fn V_SmithGGXCorrelated(NoV: f32, NoL: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let ggx_v = NoL * sqrt(NoV * NoV * (1.0 - a2) + a2);
    let ggx_l = NoV * sqrt(NoL * NoL * (1.0 - a2) + a2);
    return 0.5 / max(ggx_v + ggx_l, 1e-7);
}

fn F_Schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    let om = clamp(1.0 - cos_theta, 0.0, 1.0);
    let om2 = om * om;
    return f0 + (vec3<f32>(1.0) - f0) * (om2 * om2 * om);
}

fn F_Schlick_roughness(cos_theta: f32, f0: vec3<f32>, roughness: f32) -> vec3<f32> {
    let om = clamp(1.0 - cos_theta, 0.0, 1.0);
    let om2 = om * om;
    return f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * (om2 * om2 * om);
}

/// EnvRadiance — analytical hemisphere irradiance + GGX specular env (no cubemap upload).
fn panorama_direction(dir: vec3f) -> vec3f {
    let c = frame.environment.x;
    let s = frame.environment.y;
    return vec3f(c * dir.x - s * dir.z, dir.y, s * dir.x + c * dir.z);
}

fn world_from_panorama(dir: vec3f) -> vec3f {
    let c = frame.environment.x;
    let s = frame.environment.y;
    return vec3f(c * dir.x + s * dir.z, dir.y, -s * dir.x + c * dir.z);
}

fn env_nee_hash(screen_xy: vec2f, frame_idx: f32, salt: u32) -> vec2f {
    var v = vec3u(u32(screen_xy.x), u32(screen_xy.y), u32(frame_idx) * 17u + salt * 101u);
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3u(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    return vec2f(f32(v.x) * 2.3283064e-10, f32(v.y) * 2.3283064e-10);
}

fn tone_map(hdr: vec3<f32>, mode_exposure: f32) -> vec3<f32> {
    let c = max(hdr, vec3<f32>(0.0)) * abs(mode_exposure);
    if mode_exposure < 0.0 {
        let a = 2.51;
        let b = 0.03;
        let d = 2.43;
        let e = 0.59;
        let f = 0.14;
        return clamp((c * (a * c + b)) / (c * (d * c + e) + f), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return c / (c + vec3<f32>(1.0));
}

// Karis / Lazarov analytical Split-Sum GGX BRDF LUT approximation (F0 * x + y).
fn env_brdf_approx(roughness: f32, NoV: f32) -> vec2<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * NoV)) * r.x + r.y;
    return clamp(vec2<f32>(-1.04, 1.04) * a004 + r.zw, vec2<f32>(0.0), vec2<f32>(1.0));
}

fn env_radiance(position: vec3f, geometric: vec3f, n: vec3<f32>, v: vec3<f32>, albedo: vec3<f32>, metallic: f32, roughness: f32, screen_xy: vec2f) -> vec3<f32> {
    let NoV = clamp(dot(n, v), 1.0e-4, 1.0);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let dfg = textureSampleLevel(brdf_lut, brdf_sampler, vec2<f32>(NoV, clamp(roughness, 0.01, 1.0)), 0.0).rg;
    let FssEss = f0 * dfg.x + vec3<f32>(dfg.y);
    let Ess = dfg.x + dfg.y;
    let Ems = max(1.0 - Ess, 0.0);
    let Favg = f0 + (vec3<f32>(1.0) - f0) / 21.0;
    let FmsEms = Ems * FssEss * Favg / max(vec3<f32>(1.0) - Favg * Ems, vec3<f32>(1.0e-4));
    let spec_brdf = FssEss + FmsEms;
    let kd = albedo * (1.0 - metallic) * max(vec3<f32>(1.0) - spec_brdf, vec3<f32>(0.0));

    if frame.environment.w != 0.0 {
        // Exact Next-Event Estimation (NEE) for extracted HDRI area lights (L_total = L_residual + sum L_peak).
        let env_light_count = min(env_lights.count_pad.x, 8u);
        var nee_total = vec3<f32>(0.0);
        if env_light_count > 0u {
            let a = max(roughness * roughness, 0.002);
            let a2 = a * a;
            let lam_v = 0.5 * (sqrt(1.0 + a2 * (1.0 - NoV * NoV) / max(NoV * NoV, 1.0e-6)) - 1.0);
            let w_ms_nee = vec3<f32>(1.0) + f0 * (Ems / max(Ess, 1.0e-4));
            let kd_nee = albedo * (1.0 - metallic) * max(vec3<f32>(1.0) - FssEss * w_ms_nee, vec3<f32>(0.0)) / PI;
            let trace_nee = (frame.rt_params.w > 0.5 || frame.rt_params.x > 0.0);
            let origin = position + 0.0015 * geometric;
            let stochastic_primary_nee = frame.rt_params.z != 0.0
                && trace_nee
                && env_light_count > 2u
                && frame.light_dir.w > 0.0;
            let k_pick = u32(env_nee_hash(screen_xy, frame.rt_params.z, 77u).x * f32(env_light_count)) % env_light_count;
            let k_start = select(0u, k_pick, stochastic_primary_nee);
            let k_end = select(env_light_count, k_pick + 1u, stochastic_primary_nee);
            let nee_weight = select(1.0, f32(env_light_count), stochastic_primary_nee);
            for (var k = k_start; k < k_end; k += 1u) {
                let el = env_lights.lights[k];
                let l_center = world_from_panorama(el.dir_sin_half.xyz);
                let sin_half = el.dir_sin_half.w;
                if dot(n, l_center) + sin_half <= 0.0 {
                    continue;
                }
                var l_dir = l_center;
                if frame.rt_params.z != 0.0 && sin_half > 1.0e-4 {
                    let u = env_nee_hash(screen_xy, frame.rt_params.z, 10u + k);
                    let axis = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(l_center.y) > 0.9);
                    let t = normalize(cross(axis, l_center));
                    let b = cross(l_center, t);
                    let r_disk = sqrt(u.x) * sin_half;
                    let phi = u.y * 6.2831853;
                    l_dir = normalize(l_center + r_disk * (cos(phi) * t + sin(phi) * b));
                }
                let NoL = dot(n, l_dir);
                if NoL > 1.0e-4 {
                    var vis = 1.0;
                    let nee_luma = dot(el.flux_pad.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)) * NoL;
                    if trace_nee && (frame.light_dir.w == 0.0 || nee_luma >= 0.002) {
                        let geo_ndl = dot(l_dir, geometric);
                        if geo_ndl <= -0.04 {
                            vis = 0.0;
                        } else {
                            vis = nee_visibility(origin, l_dir) * smoothstep(-0.04, 0.04, geo_ndl);
                        }
                    }
                    if vis > 0.0 {
                        // Use exact analytical disk-broadened BRDF at l_center when the whole emitter disk
                        // is above the surface horizon (eliminates unoccluded area-light shading noise while
                        // preserving exact jittered hardware RT soft-shadow visibility).
                        let full_above = dot(n, l_center) > sin_half + 0.02;
                        let l_shade = select(l_dir, l_center, full_above);
                        let NoL_s = max(dot(n, l_shade), 1.0e-4);
                        let h = normalize(v + l_shade);
                        let NoH = max(dot(n, h), 0.0);
                        let VoH = clamp(dot(v, h), 0.0, 1.0);
                        let a_d = select(a, clamp(a + sin_half * 0.25, 0.002, 1.0), full_above || frame.rt_params.z == 0.0);
                        let ad2 = a_d * a_d;
                        let d_denom = (NoH * NoH) * (ad2 - 1.0) + 1.0;
                        let D = ad2 / (PI * d_denom * d_denom + 1.0e-7);
                        let lam_l = 0.5 * (sqrt(1.0 + a2 * (1.0 - NoL_s * NoL_s) / max(NoL_s * NoL_s, 1.0e-6)) - 1.0);
                        let G2 = 1.0 / (1.0 + lam_v + lam_l);
                        let F = F_Schlick(VoH, f0);
                        let spec_brdf_l = (D * G2 * F) / (4.0 * NoV + 1.0e-7) * w_ms_nee;
                        let diff_brdf_l = kd_nee * NoL_s;
                        nee_total += (diff_brdf_l + spec_brdf_l) * el.flux_pad.rgb * vis * nee_weight;
                    }
                }
            }
        }

        let irradiance = textureSampleLevel(environment_diffuse, environment_sampler, panorama_direction(n), 0.0).rgb;
        if frame.rt_params.w > 0.5 && frame.rt_params.y > 0.0 {
            let half_res_gi = frame.rt_params.w > 1.5;
            let w_ms = vec3<f32>(1.0) + f0 * (Ems / max(Ess, 1.0e-4));
            var diff_rad = select(irradiance, vec3<f32>(0.0), half_res_gi && frame.rt_params.x > 0.0);
            if !half_res_gi && frame.rt_params.x > 0.0 {
                diff_rad = skylight_gi_radiance(position, geometric, n, screen_xy, irradiance);
            }
            let base_f = clamp(dot(FssEss * w_ms, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
            let reuse_rough_spec = frame.rt_params.x > 0.0
                && frame.rt_params.y <= 2.0
                && ((half_res_gi && roughness >= 0.40 && metallic < 0.20)
                    || (!half_res_gi && roughness >= 0.62 && metallic < 0.05));
            var sg: vec4<f32>;
            if reuse_rough_spec {
                sg = vec4<f32>(select((FssEss * w_ms) * diff_rad, vec3<f32>(0.0), half_res_gi), base_f);
            } else {
                var base_spec = vec3<f32>(0.0);
                if frame.rt_params.y < 4.0 || roughness < 0.16 || NoV > 0.58 {
                    let refl_dir = reflect(-v, n);
                    let smoothness = clamp(1.0 - roughness, 0.0, 1.0);
                    let dom_dir = normalize(mix(n, refl_dir, smoothness * (sqrt(smoothness) + roughness)));
                    let env_spec = textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(dom_dir), roughness * frame.environment.z).rgb;
                    base_spec = (FssEss * w_ms) * env_spec;
                }
                sg = specular_gi_radiance(position, geometric, n, v, f0, roughness, screen_xy, base_spec, base_f, Ess);
            }
            let kd_rt = albedo * (1.0 - metallic) * (1.0 - sg.a);
            return (kd_rt * diff_rad + sg.rgb + nee_total) * frame.ibl_sky.w;
        }
        let refl_dir = reflect(-v, n);
        let smoothness = clamp(1.0 - roughness, 0.0, 1.0);
        let dom_dir = normalize(mix(n, refl_dir, smoothness * (sqrt(smoothness) + roughness)));
        let direction = panorama_direction(dom_dir);
        let env_spec = textureSampleLevel(environment_reflection, environment_sampler, direction, roughness * frame.environment.z).rgb;
        var diffuse: vec3f;
        if frame.rt_params.w > 1.5 && frame.rt_params.x > 0.0 {
            diffuse = vec3f(0.0);
        } else if frame.rt_params.w > 0.5 && frame.rt_params.x > 0.0 {
            diffuse = kd * skylight_gi_radiance(position, geometric, n, screen_xy, irradiance);
        } else {
            let sky = skylight_visibility(position, geometric, n, screen_xy);
            diffuse = kd * irradiance * sky;
        }
        let spec_rad = env_spec * specular_visibility(position, geometric, n, v, roughness, screen_xy);
        return (diffuse + spec_brdf * spec_rad + nee_total) * frame.ibl_sky.w;
    }
    let up = frame.ibl_sky.xyz;
    let down = frame.ibl_ground.xyz;
    let hemi = mix(down, up, n.y * 0.5 + 0.5);
    let irradiance = hemi * frame.ibl_sky.w;

    // Specular: sample env along reflection with roughness lobe blur (analytic).
    let r = reflect(-v, n);
    let spec_env = mix(down, up, r.y * 0.5 + 0.5);
    let spec_intensity = frame.ibl_sky.w * (1.0 - roughness * 0.85);
    let spec_rad_base = spec_env * spec_intensity * mix(0.35, 1.0, metallic);

    if frame.rt_params.w > 0.5 && frame.rt_params.y > 0.0 {
        let half_res_gi = frame.rt_params.w > 1.5;
        let base_spec = FssEss * spec_env * (1.0 - roughness * 0.85);
        let base_f = clamp(dot(FssEss, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
        let reuse_rough_spec = half_res_gi && roughness >= 0.40 && metallic < 0.20 && frame.rt_params.x > 0.0 && frame.rt_params.y <= 2.0;
        var sg: vec4<f32>;
        if reuse_rough_spec {
            sg = vec4<f32>(vec3<f32>(0.0), base_f);
        } else {
            sg = specular_gi_radiance(position, geometric, n, v, f0, roughness, screen_xy, base_spec, base_f, Ess);
        }
        let kd_rt = albedo * (1.0 - metallic) * (1.0 - sg.a);
        var diff_rad = select(hemi, vec3<f32>(0.0), half_res_gi && frame.rt_params.x > 0.0);
        if !half_res_gi && frame.rt_params.x > 0.0 {
            diff_rad = skylight_gi_radiance(position, geometric, n, screen_xy, hemi);
        }
        return (kd_rt * diff_rad + sg.rgb) * frame.ibl_sky.w + FmsEms * spec_rad_base * metallic;
    }

    var diffuse_ibl: vec3f;
    if frame.rt_params.w > 1.5 && frame.rt_params.x > 0.0 {
        diffuse_ibl = vec3f(0.0);
    } else if frame.rt_params.w > 0.5 && frame.rt_params.x > 0.0 {
        diffuse_ibl = kd * skylight_gi_radiance(position, geometric, n, screen_xy, hemi) * frame.ibl_sky.w;
    } else {
        diffuse_ibl = kd * irradiance * skylight_visibility(position, geometric, n, screen_xy);
    }
    let spec_rad = spec_rad_base * specular_visibility(position, geometric, n, v, roughness, screen_xy);
    let specular_ibl = spec_brdf * spec_rad;

    return diffuse_ibl + specular_ibl;
}

// Helper: Christensen-Burley wrapped diffuse + view-backlit subsurface scattering transmission.
fn eval_sss_contrib(
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    albedo: vec3<f32>,
    sss_color: vec3<f32>,
    sss_strength: f32,
    wrap: f32,
) -> vec3<f32> {
    let w = clamp(wrap, 0.05, 0.95);
    let ndl_wrap = clamp((dot(n, l) + w) / ((1.0 + w) * (1.0 + w)), 0.0, 1.0);
    // Dual-component Christensen-Burley diffusion profile (narrow surface + broad deep scatter).
    let burley_near = exp(-3.6 * (1.0 - ndl_wrap)) * 0.35;
    let burley_far = ndl_wrap * 0.65;
    let scatter_tint = mix(sss_color, sss_color * vec3<f32>(1.0, 0.55, 0.35), 0.35 * w);
    let scatter_wrap = scatter_tint * albedo * ((burley_near + burley_far) * 0.55 / PI);
    // Thin-surface / skin-edge backlit transmission lobe.
    let h_back = normalize(l + n * (0.35 + 0.45 * w));
    let v_dot_back = pow(clamp(dot(v, -h_back), 0.0, 1.0), 3.0);
    let back_trans = sss_color * (v_dot_back * (0.65 + 0.35 * w));
    return (scatter_wrap + back_trans) * sss_strength;
}

fn hair_gaussian(x: f32, mu: f32, sigma: f32) -> f32 {
    let s = max(sigma, 0.015);
    let d = (x - mu) / s;
    return exp(-0.5 * d * d) / (s * 2.5066283);
}

// Helper: Marschner hair BSDF (R, TT, TRT longitudinal Gaussian lobes + azimuthal caustic + melanin absorption).
fn eval_hair_bsdf(
    t_strand: vec3<f32>,
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    albedo: vec3<f32>,
    roughness: f32,
    hp: vec4<f32>,
) -> vec3<f32> {
    let t = normalize(t_strand);
    let sin_ti = clamp(dot(t, l), -0.999, 0.999);
    let sin_tr = clamp(dot(t, v), -0.999, 0.999);
    let theta_i = asin(sin_ti);
    let theta_r = asin(sin_tr);
    let theta_h = 0.5 * (theta_i + theta_r);
    let theta_d = 0.5 * (theta_r - theta_i);
    let cos_td = max(cos(theta_d), 0.15);
    let cos2_td = cos_td * cos_td;

    let alpha_r = hp.y;
    let alpha_tt = -0.5 * alpha_r;
    let alpha_trt = -1.5 * alpha_r + hp.z * 0.25;
    let beta_r = clamp(roughness * roughness + 0.04, 0.03, 0.65);
    let beta_tt = 0.5 * beta_r;
    let beta_trt = 2.0 * beta_r;

    let m_r = hair_gaussian(theta_h, alpha_r, beta_r);
    let m_tt = hair_gaussian(theta_h, alpha_tt, beta_tt);
    let m_trt = hair_gaussian(theta_h, alpha_trt, beta_trt);

    let l_proj = l - t * sin_ti;
    let v_proj = v - t * sin_tr;
    let l_len = length(l_proj);
    let v_len = length(v_proj);
    var cos_phi = 1.0;
    if l_len > 1.0e-5 && v_len > 1.0e-5 {
        cos_phi = clamp(dot(l_proj / l_len, v_proj / v_len), -1.0, 1.0);
    }
    let phi = acos(cos_phi);

    // Hair cuticle IOR = 1.55 -> F0 ~ 0.0465
    let f_cos = clamp(cos_td * sqrt(0.5 + 0.5 * cos_phi), 0.0, 1.0);
    let f_om = 1.0 - f_cos;
    let f_hair = 0.0465 + (1.0 - 0.0465) * (f_om * f_om * f_om * f_om * f_om);

    let n_r = 0.25 * sqrt(0.5 + 0.5 * cos_phi) * f_hair;
    let n_tt = hair_gaussian(phi, PI, 0.35) * (1.0 - f_hair) * (1.0 - f_hair);
    let caustic = 0.65 * exp(-0.5 * pow((phi - 2.35) / 0.28, 2.0));
    let n_trt = (0.17 + caustic) * (1.0 - f_hair) * (1.0 - f_hair) * f_hair;

    let sigma_a = -log(clamp(albedo, vec3<f32>(0.015), vec3<f32>(0.99)));
    let a_tt = exp(-sigma_a * 0.9);
    let a_trt = exp(-sigma_a * 1.8);

    let lobes = (vec3<f32>(m_r * n_r) + a_tt * (m_tt * n_tt) + a_trt * (m_trt * n_trt)) / cos2_td;
    let scatter_diff = albedo * (clamp((dot(n, l) + 0.55) / 1.55, 0.0, 1.0) / PI) * (0.35 + 0.65 * hp.w);
    return (scatter_diff + lobes * (0.65 + 0.75 * hp.w)) * hp.x;
}

// Helper: Estevez-Kulla ("Charlie") microflake NDF + Neubelt visibility cloth sheen.
fn eval_charlie_sheen(
    NoV: f32,
    NoL: f32,
    NoH: f32,
    sheen_color: vec3<f32>,
    sheen_roughness: f32,
    sheen_strength: f32,
) -> vec3<f32> {
    let r = clamp(sheen_roughness, 0.04, 1.0);
    let inv_r = 1.0 / r;
    let cos2h = NoH * NoH;
    let sin2h = max(1.0 - cos2h, 0.0078125);
    let d_charlie = (2.0 + inv_r) * pow(sin2h, inv_r * 0.5) / (2.0 * PI);
    let v_charlie = 1.0 / (4.0 * (NoL + NoV - NoL * NoV) + 1.0e-4);
    return sheen_color * (sheen_strength * d_charlie * v_charlie);
}

// Helper: Procedural multi-octave animated water wave normal & chromatic dispersion caustics.
fn aether_rebuild_encoded_normal(s: vec3<f32>) -> vec3<f32> {
    // BC5 samples as (x, y, 0): rebuild Z. Valid RGBA normals have B >= 0.5 and pass through.
    if s.z < 0.02 {
        let xy = s.xy * 2.0 - vec2<f32>(1.0);
        let z = sqrt(max(1.0 - dot(xy, xy), 0.0));
        return vec3<f32>(s.xy, z * 0.5 + 0.5);
    }
    return s;
}

fn water_wave_height(xz: vec2<f32>, t: f32) -> f32 {
    let w1 = sin(xz.x * 1.9 + t * 1.7 + cos(xz.y * 1.4 - t * 1.2)) * 0.5;
    let w2 = sin(xz.y * 3.1 - t * 2.3 + sin(xz.x * 2.7 + t * 1.6)) * 0.3;
    let w3 = cos((xz.x + xz.y) * 5.2 + t * 3.1) * 0.15;
    return w1 + w2 + w3;
}

fn water_caustics_rgb(xz: vec2<f32>, t: f32) -> vec3<f32> {
    let c_r = pow(clamp(0.5 + 0.5 * water_wave_height(xz * 1.45 + vec2<f32>(0.06, 0.0), t * 1.15), 0.0, 1.0), 5.0);
    let c_g = pow(clamp(0.5 + 0.5 * water_wave_height(xz * 1.45, t * 1.15), 0.0, 1.0), 5.0);
    let c_b = pow(clamp(0.5 + 0.5 * water_wave_height(xz * 1.45 - vec2<f32>(0.06, 0.04), t * 1.15), 0.0, 1.0), 5.0);
    return vec3<f32>(c_r, c_g, c_b) * 1.35;
}

fn shade_core(
    in: VsOut,
    front_facing: bool,
    base_sample: vec4<f32>,
    uv_dx: vec2<f32>,
    uv_dy: vec2<f32>,
) -> ShadeCoreOut {
    var geometric = normalize(in.normal);
    if !front_facing {
        geometric = -geometric;
    }

    // Steep Parallax Occlusion Mapping (POM) driven by normal-map concavity when detail_bump > 0 (0 cost when off).
    var shade_uv = in.uv;
    if mat_params.hair_params.x <= 0.001 && mat_params.hair_params.z > 0.001 && in.tangent_sign != 0.0 {
        let t_pom = in.tangent - geometric * dot(in.tangent, geometric);
        if dot(t_pom, t_pom) > 1.0e-12 {
            let tan_u = normalize(t_pom);
            let bitan_u = cross(geometric, tan_u) * in.tangent_sign;
            let v_world = normalize(frame.camera_pos.xyz - in.world_pos);
            let v_tan = vec3<f32>(dot(v_world, tan_u), dot(v_world, bitan_u), max(dot(v_world, geometric), 0.18));
            let pom_scale = clamp(mat_params.hair_params.z * 0.032, 0.0, 0.045);
            let delta_uv = (v_tan.xy / v_tan.z) * (pom_scale / 6.0);
            var cur_uv = in.uv;
            var cur_layer = 0.0;
            var prev_diff = 0.0;
            for (var s = 0; s < 6; s += 1) {
                let n_tap = textureSampleGrad(normal_map, material_sampler, cur_uv, uv_dx, uv_dy).xyz * 2.0 - vec3<f32>(1.0);
                let h_est = clamp(1.0 - (n_tap.x * n_tap.x + n_tap.y * n_tap.y) * 0.85, 0.0, 1.0);
                let diff = h_est - cur_layer;
                if diff <= 0.0 {
                    let w_lin = clamp(prev_diff / max(prev_diff - diff, 1.0e-4), 0.0, 1.0);
                    cur_uv = cur_uv + delta_uv * (1.0 - w_lin);
                    break;
                }
                prev_diff = diff;
                cur_uv -= delta_uv;
                cur_layer += 1.0 / 6.0;
            }
            shade_uv = cur_uv;
        }
    }

    let mr = textureSampleGrad(metallic_roughness_map, material_sampler, shade_uv, uv_dx, uv_dy);
    let emissive_sample = textureSampleGrad(emissive_map, material_sampler, shade_uv, uv_dx, uv_dy);
    let encoded_normal = aether_rebuild_encoded_normal(textureSampleGrad(normal_map, material_sampler, shade_uv, uv_dx, uv_dy).xyz);

    var n = geometric;
    var strand_tangent = normalize(select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(geometric.x) > 0.9));
    if in.tangent_sign != 0.0 {
        let t = in.tangent - geometric * dot(in.tangent, geometric);
        if dot(t, t) > 1.0e-12 {
            let tangent = normalize(t);
            strand_tangent = tangent;
            let bitangent = cross(geometric, tangent) * in.tangent_sign;
            let local = encoded_normal * 2.0 - vec3f(1.0);
            let scale = mat_params.normal_alpha.x;
            let divisor = max(1.0, abs(scale));
            let mapped = (tangent * local.x + bitangent * local.y) * (scale / divisor)
                + geometric * (local.z / divisor);
            if dot(mapped, mapped) > 1.0e-12 {
                n = normalize(mapped);
            }
        }
    }

    // Animated physical water surface normal perturbation (zero cost when water_strength == 0).
    let water_str = mat_params.water_params.x;
    var water_caustic = vec3<f32>(0.0);
    if water_str > 0.001 {
        let w_scale = mat_params.water_params.y;
        let w_t = frame.weather_params.x * mat_params.water_params.z;
        let p_xz = in.world_pos.xz * w_scale;
        let eps = 0.06;
        let h0 = water_wave_height(p_xz, w_t);
        let hx = water_wave_height(p_xz + vec2<f32>(eps, 0.0), w_t);
        let hz = water_wave_height(p_xz + vec2<f32>(0.0, eps), w_t);
        let ripple_n = normalize(vec3<f32>((h0 - hx) * 0.45, 1.0, (h0 - hz) * 0.45));
        n = normalize(mix(n, ripple_n, water_str * 0.85));
        water_caustic = water_caustics_rgb(p_xz, w_t) * water_str;
    }

    // Dynamic weather parameters (rain wetness, puddle ripples, snow accumulation + snowline).
    let w_time = weather_state.rain_wet_puddle.x;
    let rain_int = clamp(weather_state.rain_wet_puddle.y, 0.0, 1.0);
    let wetness = clamp(max(frame.weather_params.y, weather_state.rain_wet_puddle.z), 0.0, 1.0);
    let puddle_cov = clamp(weather_state.rain_wet_puddle.w, 0.0, 1.0);
    let snow_cov = clamp(max(frame.weather_params.z, weather_state.snow_wind_gust.x), 0.0, 1.0);
    let snow_h_min = weather_state.snow_wind_gust.y;
    let snow_h_mask = select(
        1.0,
        smoothstep(snow_h_min - 1.5, snow_h_min + 1.5, in.world_pos.y),
        snow_h_min > -1.0e4,
    );

    // Puddle mask + normal flattening + dual-layer concentric raindrop ripples (0 cost when dry).
    var puddle_mask = 0.0;
    if puddle_cov > 0.01 && n.y > 0.65 && snow_cov < 0.65 {
        let up_p = smoothstep(0.65, 0.90, n.y);
        let pool_n = 0.5 + 0.5 * sin(in.world_pos.x * 0.65 + cos(in.world_pos.z * 0.55))
            * cos(in.world_pos.z * 0.72 - sin(in.world_pos.x * 0.45));
        let p_thresh = mix(0.95, 0.0, puddle_cov);
        puddle_mask = smoothstep(p_thresh - 0.12, p_thresh + 0.12, pool_n * 0.45 + puddle_cov * 0.85)
            * up_p * (1.0 - smoothstep(0.35, 0.65, snow_cov));
        if puddle_mask > 0.005 {
            n = normalize(mix(n, vec3<f32>(0.0, 1.0, 0.0), puddle_mask * 0.88));
            let ripple_drv = max(rain_int, wetness);
            if ripple_drv > 0.05 {
                let r_scale = max(weather_state.wind_dir_ripple_count.z, 0.1);
                let cell1 = in.world_pos.xz * (2.15 * r_scale);
                let d1 = fract(cell1) - vec2<f32>(0.5);
                let dist1 = length(d1);
                let age1 = fract(w_time * 1.45 + fract(dot(floor(cell1), vec2<f32>(0.3183, 0.7113))));
                let ring1 = cos((dist1 - age1 * 0.48) * 28.0) * exp(-abs(dist1 - age1 * 0.48) * 11.0) * (1.0 - age1);
                let g1 = (d1 / max(dist1, 1.0e-4)) * ring1;

                let cell2 = in.world_pos.xz * (3.45 * r_scale) + vec2<f32>(1.7, 2.9);
                let d2 = fract(cell2) - vec2<f32>(0.5);
                let dist2 = length(d2);
                let age2 = fract(w_time * 1.85 + 0.37 + fract(dot(floor(cell2), vec2<f32>(0.517, 0.293))));
                let ring2 = cos((dist2 - age2 * 0.48) * 28.0) * exp(-abs(dist2 - age2 * 0.48) * 11.0) * (1.0 - age2);
                let g2 = (d2 / max(dist2, 1.0e-4)) * ring2;

                n = normalize(n + vec3<f32>(g1.x + g2.x * 0.65, 0.0, g1.y + g2.y * 0.65) * (puddle_mask * ripple_drv * 0.26));
            }
        }
    }

    // Zero-loop high-frequency 3D micro-detail normal bump (fabric weave / skin pores / stone grain; 0 cost when off).
    if mat_params.hair_params.x <= 0.001 && mat_params.hair_params.z > 0.001 {
        let wp_f = in.world_pos * 185.0;
        let gx = cos(wp_f.x) * sin(wp_f.z + wp_f.y * 0.7);
        let gy = cos(wp_f.y * 1.13 + wp_f.x * 0.5) * sin(wp_f.z * 0.9);
        let gz = sin(wp_f.z) * cos(wp_f.x * 0.85 - wp_f.y);
        n = normalize(n + vec3<f32>(gx, gy, gz) * (mat_params.hair_params.z * 0.16));
    }

    // Base color consumes sRGB RGB (alpha already handled by MASK cutoff above).
    var albedo = in.albedo_metallic.xyz * base_sample.rgb;
    var metallic = clamp(in.albedo_metallic.w * mr.b, 0.0, 1.0);
    var roughness = max(in.roughness * mr.g, 0.04);

    // Real-life dynamic weather material response (wet porosity darkening, clearcoat film, puddle specular, snow).
    var coat_strength = mat_params.coat_ior_aniso.x;
    var coat_roughness = max(mat_params.coat_ior_aniso.y, 0.02);
    var f0_wet_boost = 0.0;
    if wetness > 0.001 {
        let up_wet = smoothstep(0.25, 0.82, n.y);
        let porous = 1.0 - metallic;
        let cloth_damp = 1.0 - smoothstep(0.72, 0.92, roughness) * (1.0 - up_wet);
        albedo *= mix(1.0, mix(0.76, 0.52, up_wet), wetness * porous);
        roughness = mix(roughness, mix(0.42, 0.06, up_wet), wetness * 0.75 * cloth_damp);
        coat_strength = max(coat_strength, wetness * 0.85 * up_wet);
        coat_roughness = min(coat_roughness, 0.03);
        f0_wet_boost = wetness * up_wet * 0.025;
    }
    if puddle_mask > 0.005 {
        roughness = mix(roughness, 0.03, puddle_mask);
        coat_strength = max(coat_strength, puddle_mask * 0.92);
        coat_roughness = min(coat_roughness, 0.025);
        f0_wet_boost = max(f0_wet_boost, puddle_mask * 0.028);
    }
    if snow_cov > 0.001 && snow_h_mask > 0.001 {
        let snow_mask = smoothstep(0.52, 0.86, n.y) * snow_cov * snow_h_mask;
        if snow_mask > 0.001 {
            n = normalize(mix(n, vec3<f32>(0.0, 1.0, 0.0), snow_mask * 0.45));
            albedo = mix(albedo, vec3<f32>(0.91, 0.94, 0.98), snow_mask);
            metallic = mix(metallic, 0.0, snow_mask);
            let sp_cell = floor(in.world_pos * 48.0);
            let sp_h = fract(sin(dot(sp_cell, vec3<f32>(12.9898, 78.233, 37.719))) * 43758.5453);
            let sparkle = select(0.0, 1.0, sp_h > 0.965);
            let snow_rough = mix(0.48, 0.08, sparkle * snow_mask);
            roughness = mix(roughness, snow_rough, snow_mask);
        }
    }

    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let l = normalize(frame.light_dir.xyz);
    let h = normalize(v + l);
    let NoV = max(dot(n, v), 0.0);
    let NoL = max(dot(n, l), 0.0);
    let NoH = max(dot(n, h), 0.0);
    let VoH = max(dot(v, h), 0.0);

    // Water Beer-Lambert depth absorption tinting.
    if water_str > 0.001 {
        let depth_est = mat_params.water_params.w / max(NoV, 0.15);
        let beer = exp(-depth_est * vec3<f32>(0.42, 0.12, 0.06));
        albedo = mix(albedo, albedo * beer + water_caustic * beer * 0.35, water_str);
        roughness = mix(roughness, 0.04, water_str);
    }

    // Exact dielectric F0 from IOR when specified (water = 1.333 -> 0.020, glass = 1.5 -> 0.040).
    let custom_ior = mat_params.coat_ior_aniso.z;
    var f0_dielectric = 0.04 + f0_wet_boost;
    if custom_ior > 1.0 {
        let r0 = (custom_ior - 1.0) / (custom_ior + 1.0);
        f0_dielectric = clamp(r0 * r0, 0.005, 0.5);
    }
    let f0_coat = select(0.04, f0_dielectric, custom_ior > 1.0);
    let f0 = mix(vec3<f32>(f0_dielectric), albedo, metallic);
    let D = D_GGX(NoH, roughness);
    let V = V_SmithGGXCorrelated(NoV, NoL, roughness);
    let F = F_Schlick(VoH, f0);
    let spec = D * V * F;
    let sss_str = mat_params.sss_color_strength.w;
    let hair_str = mat_params.hair_params.x;
    let sheen_str = select(0.0, mat_params.hair_params.w, hair_str <= 0.001 && mat_params.hair_params.w > 0.001);
    let sheen_color = mix(vec3<f32>(1.0), albedo, 0.45);
    let sheen_rough = 0.35;
    let sheen_diff_scale = max(
        1.0 - max(sheen_color.r, max(sheen_color.g, sheen_color.b)) * clamp(sheen_str, 0.0, 1.0) * 0.25,
        0.65,
    );
    let kd = (vec3<f32>(1.0) - F) * (1.0 - metallic) * (1.0 - sss_str * 0.35) * sheen_diff_scale;
    let diffuse = kd * albedo / PI;
    let radiance = frame.light_color.xyz * frame.light_dir.w;
    var direct = vec3f(0.0);
    if frame.light_dir.w != 0.0 {
        let sun_vis = select(0.0, sun_visibility(in.world_pos, geometric, l, in.clip.xy), NoL > 0.0 || sss_str > 0.001 || hair_str > 0.001);
        if NoL > 0.0 || hair_str > 0.001 {
            var base_brdf = (diffuse + spec) * NoL;
            if sheen_str > 0.001 && NoL > 0.0 {
                base_brdf += eval_charlie_sheen(NoV, NoL, NoH, sheen_color, sheen_rough, sheen_str) * NoL;
            }
            if hair_str > 0.001 {
                let hair_b = eval_hair_bsdf(strand_tangent, n, v, l, albedo, roughness, mat_params.hair_params) * max(NoL, 0.25);
                base_brdf = mix(base_brdf, hair_b, hair_str);
            }
            if coat_strength > 0.001 && NoL > 0.0 {
                let D_c = D_GGX(NoH, coat_roughness);
                let V_c = V_SmithGGXCorrelated(NoV, NoL, coat_roughness);
                let F_c = F_Schlick(VoH, vec3<f32>(f0_coat)).x * coat_strength;
                let coat_spec = D_c * V_c * F_c;
                base_brdf = base_brdf * (1.0 - F_c) + vec3<f32>(coat_spec * NoL);
            }
            direct = base_brdf * radiance * sun_vis;
        }
        if sss_str > 0.001 {
            let sss_c = eval_sss_contrib(n, v, l, albedo, mat_params.sss_color_strength.rgb, sss_str, mat_params.coat_ior_aniso.w);
            direct += sss_c * radiance * max(sun_vis, 0.25);
        }
        if water_str > 0.001 && NoL > 0.0 {
            direct += water_caustic * radiance * (NoL * sun_vis * 0.28);
        }
    }

    // Dynamic local point & spot lights (up to 128, Cook-Torrance GGX + spot cone + ReSTIR-style RT shadow budget).
    let light_count = min(point_lights.count_flags.x, 128u);
    let shadow_caster_count = point_lights.count_flags.y;
    let use_reservoir = shadow_caster_count > local_shadow_ray_budget();
    let px_hash = fract(52.9829189 * fract(dot(in.clip.xy + vec2f(frame.rt_params.z * 5.588, frame.rt_params.z * 7.123), vec2f(0.06711056, 0.00583715))));
    var shadow_rays_traced = 0u;
    for (var li = 0u; li < light_count; li += 1u) {
        let pl = point_lights.lights[li];
        let to_light = pl.position_radius.xyz - in.world_pos;
        let dist_sq = dot(to_light, to_light);
        let radius = pl.position_radius.w;
        if dist_sq >= radius * radius || dist_sq < 1.0e-6 {
            continue;
        }
        let dist = sqrt(dist_sq);
        let l_p = to_light / dist;
        let NoL_p = max(dot(n, l_p), 0.0);
        if (NoL_p <= 0.0 || dot(l_p, geometric) <= -0.02) && sss_str <= 0.001 && hair_str <= 0.001 {
            continue;
        }
        var cone_atten = 1.0;
        let outer_cos = pl.direction_cone.w;
        if outer_cos > -0.999 {
            let cos_theta = dot(-l_p, normalize(pl.direction_cone.xyz));
            if cos_theta <= outer_cos {
                continue;
            }
            let inner_cos = min(outer_cos + 0.12, 0.999);
            cone_atten = smoothstep(outer_cos, inner_cos, cos_theta);
        }
        let ratio = dist / radius;
        let r2 = ratio * ratio;
        let window = max(1.0 - r2 * r2, 0.0);
        let atten = (window * window) / max(dist_sq, 0.001) * cone_atten;
        let word = li / 32u;
        let bit = 1u << (li % 32u);
        let mask_word = select(
            select(point_lights.shadow_mask.z, point_lights.shadow_mask.w, word == 3u),
            select(point_lights.shadow_mask.x, point_lights.shadow_mask.y, word == 1u),
            word < 2u,
        );
        var vis_p = 1.0;
        let max_pl_luma = dot(pl.color_intensity.rgb, vec3<f32>(0.2126, 0.7152, 0.0722))
            * pl.color_intensity.w
            * atten
            * max(NoL_p, 0.05);
        if (mask_word & bit) != 0u && max_pl_luma >= 0.0025 {
            let trace_this = !use_reservoir || (shadow_rays_traced < local_shadow_ray_budget() && fract(px_hash + f32(li) * 0.6180339) < (4.0 / f32(shadow_caster_count)));
            if trace_this {
                var shadow_dir = l_p;
                var shadow_dist = dist;
                if frame.rt_params.z != 0.0 {
                    let emitter_r = min(clamp(radius * 0.015, 0.04, 0.14), dist * 0.35);
                    let u_pt = env_nee_hash(in.clip.xy, frame.rt_params.z, 30u + li);
                    let p_axis = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(l_p.y) > 0.9);
                    let p_t = normalize(cross(p_axis, l_p));
                    let p_b = cross(l_p, p_t);
                    let p_rad = sqrt(u_pt.x) * emitter_r;
                    let p_phi = u_pt.y * 6.2831853;
                    let to_jittered = to_light + p_rad * (cos(p_phi) * p_t + sin(p_phi) * p_b);
                    shadow_dist = max(length(to_jittered), 0.02);
                    shadow_dir = to_jittered / shadow_dist;
                }
                vis_p = local_shadow_visibility(li, in.world_pos, geometric, shadow_dir, shadow_dist);
                shadow_rays_traced += 1u;
                if vis_p <= 0.0 && sss_str <= 0.001 {
                    continue;
                }
            }
        }
        let rad_p = pl.color_intensity.rgb * pl.color_intensity.w * atten * vis_p;
        if NoL_p > 0.0 || hair_str > 0.001 {
            let h_p = normalize(v + l_p);
            let NoH_p = max(dot(n, h_p), 0.0);
            let VoH_p = max(dot(v, h_p), 0.0);
            let D_p = D_GGX(NoH_p, roughness);
            let V_p = V_SmithGGXCorrelated(NoV, NoL_p, roughness);
            let F_p = F_Schlick(VoH_p, f0);
            let spec_p = D_p * V_p * F_p;
            let kd_p = (vec3<f32>(1.0) - F_p) * (1.0 - metallic) * (1.0 - sss_str * 0.35) * sheen_diff_scale;
            let diff_p = kd_p * albedo / PI;
            var pt_brdf = (diff_p + spec_p) * NoL_p;
            if sheen_str > 0.001 && NoL_p > 0.0 {
                pt_brdf += eval_charlie_sheen(NoV, NoL_p, NoH_p, sheen_color, sheen_rough, sheen_str) * NoL_p;
            }
            if hair_str > 0.001 {
                let hair_p = eval_hair_bsdf(strand_tangent, n, v, l_p, albedo, roughness, mat_params.hair_params) * max(NoL_p, 0.25);
                pt_brdf = mix(pt_brdf, hair_p, hair_str);
            }
            if coat_strength > 0.001 && NoL_p > 0.0 {
                let D_cp = D_GGX(NoH_p, coat_roughness);
                let V_cp = V_SmithGGXCorrelated(NoV, NoL_p, coat_roughness);
                let F_cp = F_Schlick(VoH_p, vec3<f32>(f0_coat)).x * coat_strength;
                pt_brdf = pt_brdf * (1.0 - F_cp) + vec3<f32>(D_cp * V_cp * F_cp * NoL_p);
            }
            direct += pt_brdf * rad_p;
        }
        if sss_str > 0.001 {
            let sss_p = eval_sss_contrib(n, v, l_p, albedo, mat_params.sss_color_strength.rgb, sss_str, mat_params.coat_ior_aniso.w);
            direct += sss_p * pl.color_intensity.rgb * pl.color_intensity.w * atten * max(vis_p, 0.25);
        }
    }

    var ibl = env_radiance(in.world_pos, geometric, n, v, albedo, metallic, roughness, in.clip.xy);
    if sss_str > 0.001 {
        let sss_hemi = mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, n.y * 0.5 + 0.5);
        ibl += mat_params.sss_color_strength.rgb * albedo * sss_hemi * (0.22 * sss_str * frame.ibl_sky.w);
    }
    if hair_str > 0.001 {
        let hemi_dir = normalize(mix(n, vec3<f32>(0.0, 1.0, 0.0), 0.5));
        let hair_ibl = eval_hair_bsdf(strand_tangent, n, v, hemi_dir, albedo, roughness, mat_params.hair_params);
        ibl = mix(ibl, hair_ibl * frame.ibl_sky.xyz * frame.ibl_sky.w, hair_str * 0.55);
    }
    // Estevez-Kulla / Charlie grazing fabric sheen rim scatter (zero cost when sheen_str == 0).
    if sheen_str > 0.001 {
        let graz = pow(clamp(1.0 - NoV, 0.0, 1.0), 3.0) * sheen_str;
        let charlie_ibl = eval_charlie_sheen(NoV, max(NoV, 0.2), sqrt(max(0.5 * (1.0 + NoV), 0.01)), sheen_color, sheen_rough, sheen_str);
        ibl += (sheen_color * (graz * 0.32) + charlie_ibl * 0.14) * frame.ibl_sky.w;
    }
    // Clearcoat IBL specular reflection lobe (zero cost when coat_strength == 0).
    if coat_strength > 0.001 {
        let coat_f = F_Schlick(NoV, vec3<f32>(f0_coat)).x * coat_strength;
        let r_coat = reflect(-v, n);
        let coat_env = select(
            mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, r_coat.y * 0.5 + 0.5),
            textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(r_coat), coat_roughness * frame.environment.z).rgb,
            frame.environment.w != 0.0,
        );
        ibl = ibl * (1.0 - coat_f * 0.5) + coat_env * (coat_f * frame.ibl_sky.w);
    }
    let emission = in.emission * emissive_sample.rgb;
    var color = direct + ibl + emission;
    var out_alpha = 1.0;
    if mat_params.normal_alpha.w > 0.5 {
        if custom_ior > 1.01 && frame.rt_params.w > 0.5 {
            let refr_rad = refraction_hit_radiance(in.world_pos, geometric, n, v, custom_ior, albedo, in.clip.xy);
            let f_glass = F_Schlick(NoV, f0).x;
            color = mix(refr_rad, color, clamp(f_glass + 0.10, 0.12, 0.95));
            out_alpha = 1.0;
        } else {
            let fresnel_a = pow(clamp(1.0 - NoV, 0.0, 1.0), 5.0);
            out_alpha = clamp(mix(base_sample.a, 1.0, fresnel_a * 0.85), 0.08, 1.0);
        }
    }
    let mapped = tone_map(color, frame.ibl_ground.w);

    var out: ShadeCoreOut;
    out.color = vec4<f32>(mapped, out_alpha);
    // aux: encoded normal + roughness for MirrorDepth / BounceField
    out.aux = vec4<f32>(n * 0.5 + 0.5, roughness);
    out.hdr = vec4<f32>(color, out_alpha);
    out.motion = vec2<f32>(0.0);
    out.albedo_metallic = vec4<f32>(clamp(albedo, vec3<f32>(0.0), vec3<f32>(1.0)), clamp(metallic, 0.0, 1.0));
    return out;
}

fn finish_temporal(in: VsOut, shaded: ShadeCoreOut) -> ShadeCoreOut {
    var out = shaded;
    if (in.history_valid > 0.5 && in.previous_clip.w > 1e-4) {
        let previous_ndc = in.previous_clip.xy / in.previous_clip.w;
        let previous_px = (previous_ndc * vec2<f32>(0.5, -0.5) + 0.5) * frame.viewport_jitter.xy;
        let current_px = in.clip.xy - frame.viewport_jitter.zw;
        out.motion = clamp(previous_px - current_px, vec2<f32>(-65504.0), vec2<f32>(65504.0));
        out.hdr.a = clamp(in.previous_clip.w, 0.0, 65504.0);
    } else {
        out.hdr.a = 0.0;
    }
    return out;
}

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) front_facing: bool) -> FsOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let base_sample = textureSampleGrad(base_color_map, material_sampler, in.uv, uv_dx, uv_dy);
    if mat_params.normal_alpha.y > 0.0 && base_sample.a < mat_params.normal_alpha.y {
        discard;
    }
    let shaded = shade_core(in, front_facing, base_sample, uv_dx, uv_dy);
    return FsOut(shaded.color, shaded.aux);
}

@fragment
fn fs_temporal(in: VsOut, @builtin(front_facing) front_facing: bool) -> TemporalOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let base_sample = textureSampleGrad(base_color_map, material_sampler, in.uv, uv_dx, uv_dy);
    if mat_params.normal_alpha.y > 0.0 && base_sample.a < mat_params.normal_alpha.y {
        discard;
    }
    let shaded = finish_temporal(in, shade_core(in, front_facing, base_sample, uv_dx, uv_dy));
    return TemporalOut(shaded.color, shaded.aux, shaded.hdr, shaded.motion);
}

@fragment
fn fs_temporal_blend(in: VsOut, @builtin(front_facing) front_facing: bool) -> TemporalOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let base_sample = textureSampleGrad(base_color_map, material_sampler, in.uv, uv_dx, uv_dy);
    if mat_params.normal_alpha.y > 0.0 && base_sample.a < mat_params.normal_alpha.y {
        discard;
    }
    let shaded = shade_core(in, front_facing, base_sample, uv_dx, uv_dy);
    return TemporalOut(shaded.color, shaded.aux, shaded.hdr, shaded.motion);
}

@fragment
fn fs_main_earlyz(in: VsOut, @builtin(front_facing) front_facing: bool) -> FsOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let base_sample = textureSampleGrad(base_color_map, material_sampler, in.uv, uv_dx, uv_dy);
    let shaded = shade_core(in, front_facing, base_sample, uv_dx, uv_dy);
    return FsOut(shaded.color, shaded.aux);
}

@fragment
fn fs_temporal_earlyz(in: VsOut, @builtin(front_facing) front_facing: bool) -> TemporalOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let base_sample = textureSampleGrad(base_color_map, material_sampler, in.uv, uv_dx, uv_dy);
    let shaded = finish_temporal(in, shade_core(in, front_facing, base_sample, uv_dx, uv_dy));
    return TemporalOut(shaded.color, shaded.aux, shaded.hdr, shaded.motion);
}

@fragment
fn fs_main_restir(in: VsOut, @builtin(front_facing) front_facing: bool) -> RestirFsOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let base_sample = textureSampleGrad(base_color_map, material_sampler, in.uv, uv_dx, uv_dy);
    if mat_params.normal_alpha.y > 0.0 && base_sample.a < mat_params.normal_alpha.y {
        discard;
    }
    let shaded = shade_core(in, front_facing, base_sample, uv_dx, uv_dy);
    return RestirFsOut(shaded.color, shaded.aux, shaded.albedo_metallic);
}

@fragment
fn fs_temporal_restir(in: VsOut, @builtin(front_facing) front_facing: bool) -> RestirTemporalOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let base_sample = textureSampleGrad(base_color_map, material_sampler, in.uv, uv_dx, uv_dy);
    if mat_params.normal_alpha.y > 0.0 && base_sample.a < mat_params.normal_alpha.y {
        discard;
    }
    let shaded = finish_temporal(in, shade_core(in, front_facing, base_sample, uv_dx, uv_dy));
    return RestirTemporalOut(shaded.color, shaded.aux, shaded.hdr, shaded.motion, shaded.albedo_metallic);
}

@fragment
fn fs_temporal_restir_blend(in: VsOut, @builtin(front_facing) front_facing: bool) -> RestirTemporalOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let base_sample = textureSampleGrad(base_color_map, material_sampler, in.uv, uv_dx, uv_dy);
    if mat_params.normal_alpha.y > 0.0 && base_sample.a < mat_params.normal_alpha.y {
        discard;
    }
    let shaded = shade_core(in, front_facing, base_sample, uv_dx, uv_dy);
    return RestirTemporalOut(shaded.color, shaded.aux, shaded.hdr, shaded.motion, shaded.albedo_metallic);
}

@fragment
fn fs_main_earlyz_restir(in: VsOut, @builtin(front_facing) front_facing: bool) -> RestirFsOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let base_sample = textureSampleGrad(base_color_map, material_sampler, in.uv, uv_dx, uv_dy);
    let shaded = shade_core(in, front_facing, base_sample, uv_dx, uv_dy);
    return RestirFsOut(shaded.color, shaded.aux, shaded.albedo_metallic);
}

@fragment
fn fs_temporal_earlyz_restir(in: VsOut, @builtin(front_facing) front_facing: bool) -> RestirTemporalOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let base_sample = textureSampleGrad(base_color_map, material_sampler, in.uv, uv_dx, uv_dy);
    let shaded = finish_temporal(in, shade_core(in, front_facing, base_sample, uv_dx, uv_dy));
    return RestirTemporalOut(shaded.color, shaded.aux, shaded.hdr, shaded.motion, shaded.albedo_metallic);
}
"#;

const VERTEX_ATTRS: &[wgpu::VertexAttribute] = &[
    wgpu::VertexAttribute {
        offset: 0,
        shader_location: 0,
        format: wgpu::VertexFormat::Float32x3,
    },
    wgpu::VertexAttribute {
        offset: 12,
        shader_location: 1,
        format: wgpu::VertexFormat::Float32x3,
    },
    wgpu::VertexAttribute {
        offset: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
        shader_location: 13,
        format: wgpu::VertexFormat::Float32x2,
    },
    wgpu::VertexAttribute {
        offset: std::mem::size_of::<Vertex>() as wgpu::BufferAddress + 8,
        shader_location: 14,
        format: wgpu::VertexFormat::Float32x4,
    },
];

const INSTANCE_ATTRS: &[wgpu::VertexAttribute] = &[
    wgpu::VertexAttribute {
        offset: 0,
        shader_location: 2,
        format: wgpu::VertexFormat::Float32x4,
    },
    wgpu::VertexAttribute {
        offset: 16,
        shader_location: 3,
        format: wgpu::VertexFormat::Float32x4,
    },
    wgpu::VertexAttribute {
        offset: 32,
        shader_location: 4,
        format: wgpu::VertexFormat::Float32x4,
    },
    wgpu::VertexAttribute {
        offset: 48,
        shader_location: 5,
        format: wgpu::VertexFormat::Float32x4,
    },
    wgpu::VertexAttribute {
        offset: 64,
        shader_location: 6,
        format: wgpu::VertexFormat::Float32x4,
    },
    wgpu::VertexAttribute {
        offset: 80,
        shader_location: 7,
        format: wgpu::VertexFormat::Float32x4,
    },
];

pub fn vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<DrawVertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: VERTEX_ATTRS,
    }
}

pub fn instance_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<InstanceGpu>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: INSTANCE_ATTRS,
    }
}
