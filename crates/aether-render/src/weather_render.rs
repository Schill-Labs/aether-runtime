//! Weather Rendering Pass: `WeatherRenderState` hook, top-down roof-occlusion depth map,
//! camera-following GPU precipitation (rain, corrosive rain, snow, sand/ash, mist), procedural 3D
//! lightning bolt geometry, and distant volumetric storm-approach cloud wall.
//!
//! Zero `serde`. Zero GPU cost when weather effects are inactive.

use crate::pso::PsoDeviceExt;
use crate::froxel_fog::{
    camera_forward, inv_vp_array, FroxelUniformsGpu, WeatherFrontGpu, MAX_WEATHER_FRONTS_GPU,
};
use crate::pbr::PointLight;
use crate::temporal::HDR_FORMAT;
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

pub const ROOF_OCCLUSION_SIZE: u32 = 512;
pub const ROOF_OCCLUSION_HALF_EXTENT_M: f32 = 32.0;
pub const ROOF_OCCLUSION_TOP_OFFSET_M: f32 = 80.0;
pub const ROOF_OCCLUSION_BOTTOM_OFFSET_M: f32 = 20.0;
pub const PRECIP_PARTICLE_COUNT: u32 = 16_384;
pub const MAX_LIGHTNING_VERTS: usize = 4096;

pub type RoofDraw = (i32, std::ops::Range<u32>, [[f32; 4]; 4]);

/// Procedural 3D lightning bolt polyline descriptor passed inside [`WeatherRenderState`].
#[derive(Clone, Debug, PartialEq)]
pub struct LightningBoltDesc {
    pub segments: Vec<([f32; 3], [f32; 3])>,
    pub color: [f32; 3],
    pub width_m: f32,
    pub intensity: f32,
}

/// Single per-frame render hook struct submitted via `Renderer::set_weather_render_state`.
#[derive(Clone, Debug, PartialEq)]
pub struct WeatherRenderState {
    pub froxel_enabled: bool,
    pub time_s: f32,
    pub dt_s: f32,
    /// Clear-air baseline visibility (m) from the camera's active region.
    /// Note: active weather front discs are evaluated per-froxel in world XZ, while clear-air
    /// baseline uses the camera's region `clear_visibility_m` (unlike CPU `visibility_between`,
    /// which samples each ray point's own region), so clear-air haze can differ slightly across
    /// a region boundary.
    pub base_visibility_m: f32,
    pub base_fog_color: [f32; 3],
    pub fog_height_falloff: f32,
    pub sun_direction: [f32; 3],
    pub sun_color: [f32; 3],
    pub sun_intensity: f32,
    pub moon_direction: [f32; 3],
    pub moon_color: [f32; 3],
    pub moon_intensity: f32,
    pub fronts: Vec<WeatherFrontGpu>,
    /// `0=none, 1=rain, 2=corrosive_rain, 3=snow, 4=sand_ash, 5=mist`
    pub precipitation_kind: u32,
    pub precipitation_intensity: f32,
    pub precipitation_tint: [f32; 3],
    pub wind_velocity: [f32; 3],
    pub wetness: f32,
    pub puddle_level: f32,
    pub snow_coverage: f32,
    pub sky_flash_intensity: f32,
    pub sky_flash_color: [f32; 3],
    pub lightning_bolts: Vec<LightningBoltDesc>,
    pub lightning_light: Option<PointLight>,
    pub approach_sky_tint: [f32; 3],
    pub approach_light_tint: [f32; 3],
    pub approach_factor: f32,
}

impl Default for WeatherRenderState {
    fn default() -> Self {
        Self {
            froxel_enabled: false,
            time_s: 0.0,
            dt_s: 1.0 / 60.0,
            base_visibility_m: 300.0,
            base_fog_color: [0.64, 0.70, 0.78],
            fog_height_falloff: 0.02,
            sun_direction: [0.4, 0.75, 0.52],
            sun_color: [1.0, 0.96, 0.88],
            sun_intensity: 3.0,
            moon_direction: [-0.4, 0.35, -0.52],
            moon_color: [0.70, 0.76, 0.86],
            moon_intensity: 0.0,
            fronts: Vec::new(),
            precipitation_kind: 0,
            precipitation_intensity: 0.0,
            precipitation_tint: [0.78, 0.85, 0.94],
            wind_velocity: [2.0, 0.0, 0.5],
            wetness: 0.0,
            puddle_level: 0.0,
            snow_coverage: 0.0,
            sky_flash_intensity: 0.0,
            sky_flash_color: [0.85, 0.92, 1.0],
            lightning_bolts: Vec::new(),
            lightning_light: None,
            approach_sky_tint: [0.24, 0.30, 0.42],
            approach_light_tint: [0.84, 0.78, 0.62],
            approach_factor: 0.0,
        }
    }
}

impl WeatherRenderState {
    pub fn has_any_active_pass(&self) -> bool {
        self.froxel_enabled
            || (self.precipitation_kind != 0 && self.precipitation_intensity > 0.01)
            || !self.lightning_bolts.is_empty()
            || self.approach_factor > 0.01
            || self.sky_flash_intensity > 0.01
            || !self.fronts.is_empty()
    }

    /// Evaluate effective horizontal visibility (metres) at `eye` using the exact same
    /// `LN_10 / vis` front-blending formula as `froxel_fog.rs` and `visibility_between`.
    pub fn camera_visibility_m(&self, eye: Vec3) -> f32 {
        const LN_10: f32 = std::f32::consts::LN_10;
        let base_vis = self.base_visibility_m.max(1.0);
        let base_sigma = LN_10 / base_vis;
        let mut sigma = base_sigma;
        for f in self.fronts.iter().take(MAX_WEATHER_FRONTS_GPU) {
            let strength = f.tint_strength[3];
            let rad = f.center_radius_vis[2];
            if strength <= 1.0e-4 || rad <= 1.0e-2 {
                continue;
            }
            let dx = eye.x - f.center_radius_vis[0];
            let dz = eye.z - f.center_radius_vis[1];
            let d = (dx * dx + dz * dz).sqrt();
            if d < rad {
                let fade_band = f.wall_approach_cloud[3].min(rad * 0.35).max(1.0);
                let inner = (rad - fade_band).max(0.0);
                let sw = if d > inner {
                    let t = ((rad - d) / fade_band).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                } else {
                    1.0
                };
                let w = sw * strength;
                let f_sigma = LN_10 / f.center_radius_vis[3].max(1.0);
                sigma += w * (f_sigma - base_sigma).max(0.0);
            }
        }
        LN_10 / sigma.max(1.0e-6)
    }

    pub fn build_froxel_uniforms(
        &self,
        vp: Mat4,
        eye: [f32; 3],
        target: [f32; 3],
        cam_znear: f32,
        cam_zfar: f32,
    ) -> FroxelUniformsGpu {
        let mut fronts = [WeatherFrontGpu::default(); MAX_WEATHER_FRONTS_GPU];
        let count = self.fronts.len().min(MAX_WEATHER_FRONTS_GPU);
        fronts[..count].copy_from_slice(&self.fronts[..count]);
        let fwd = camera_forward(eye, target);
        FroxelUniformsGpu {
            inv_view_proj: inv_vp_array(vp),
            camera_pos_near: [eye[0], eye[1], eye[2], 0.25],
            fog_far_falloff_base_vis: [
                cam_zfar.clamp(50.0, 800.0),
                self.fog_height_falloff.max(0.0),
                self.base_visibility_m.max(1.0),
                self.time_s,
            ],
            base_fog_color_count: [
                self.base_fog_color[0],
                self.base_fog_color[1],
                self.base_fog_color[2],
                count as f32,
            ],
            sun_dir_intensity: [
                self.sun_direction[0],
                self.sun_direction[1],
                self.sun_direction[2],
                self.sun_intensity.max(0.0),
            ],
            sun_color_phase: [self.sun_color[0], self.sun_color[1], self.sun_color[2], 0.62],
            moon_dir_intensity: [
                self.moon_direction[0],
                self.moon_direction[1],
                self.moon_direction[2],
                self.moon_intensity.max(0.0),
            ],
            moon_color_flash: [
                self.moon_color[0],
                self.moon_color[1],
                self.moon_color[2],
                self.sky_flash_intensity.max(0.0),
            ],
            approach_tint_factor: [
                self.approach_light_tint[0],
                self.approach_light_tint[1],
                self.approach_light_tint[2],
                self.approach_factor.clamp(0.0, 1.0),
            ],
            cam_fwd_znear: [fwd[0], fwd[1], fwd[2], cam_znear.max(0.01)],
            cam_zfar_pad: [cam_zfar.max(cam_znear + 1.0), 0.0, 0.0, 0.0],
            fronts,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RoofDepthUniforms {
    roof_view_proj: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RoofInstanceMatrix {
    model: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PrecipUniformsGpu {
    view_proj: [[f32; 4]; 4],
    roof_view_proj: [[f32; 4]; 4],
    camera_pos_time: [f32; 4],
    camera_right_dt: [f32; 4],
    camera_up_kind: [f32; 4],
    wind_intensity: [f32; 4],
    tint_box_half: [f32; 4],
    roof_top_range_pad: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PrecipParticleGpu {
    pos_seed: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BoltVertexGpu {
    position: [f32; 3],
    u_edge: f32,
    color_hdr: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BoltUniformsGpu {
    view_proj: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct StormWallUniformsGpu {
    inv_view_proj: [[f32; 4]; 4],
    camera_pos_time: [f32; 4],
    approach_sky_factor: [f32; 4],
    flash_color_int: [f32; 4],
    counts_pad: [u32; 4],
    fronts: [WeatherFrontGpu; MAX_WEATHER_FRONTS_GPU],
}

const ROOF_DEPTH_WGSL: &str = r#"
struct RoofUniforms {
    roof_view_proj: mat4x4<f32>,
};
struct RoofInstance {
    model: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> roof_u: RoofUniforms;
@group(0) @binding(1) var<storage, read> roof_instances: array<RoofInstance>;

struct VsIn {
    @location(0) position: vec3<f32>,
};

@vertex
fn vs_main(in: VsIn, @builtin(instance_index) inst_idx: u32) -> @builtin(position) vec4<f32> {
    let world = roof_instances[inst_idx].model * vec4<f32>(in.position, 1.0);
    return roof_u.roof_view_proj * world;
}
"#;

const PRECIP_WGSL: &str = r#"
struct PrecipUniforms {
    view_proj: mat4x4<f32>,
    roof_view_proj: mat4x4<f32>,
    camera_pos_time: vec4<f32>,
    camera_right_dt: vec4<f32>,
    camera_up_kind: vec4<f32>,
    wind_intensity: vec4<f32>,
    tint_box_half: vec4<f32>,
    roof_top_range_pad: vec4<f32>,
};

struct Particle {
    pos_seed: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: PrecipUniforms;
@group(0) @binding(1) var<storage, read_write> particles: array<Particle>;

fn wrap_coord(val: f32, center: f32, half_ext: f32) -> f32 {
    let span = half_ext * 2.0;
    let rel = val - (center - half_ext);
    let wrapped = rel - floor(rel / span) * span;
    return (center - half_ext) + wrapped;
}

@compute @workgroup_size(64)
fn step_precip_cs(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&particles)) {
        return;
    }
    var p = particles[idx];
    let dt = clamp(u.camera_right_dt.w, 0.0, 0.1);
    let kind = u32(u.camera_up_kind.w + 0.5);
    let seed = p.pos_seed.w;
    let t = u.camera_pos_time.w;

    var fall_speed = 15.0;
    var wind_scale = 0.35;
    var swirl = vec3<f32>(0.0);
    if (kind == 2u) {
        fall_speed = 16.5;
        wind_scale = 0.45;
    } else if (kind == 3u) {
        fall_speed = 1.9 + fract(seed * 7.13) * 0.8;
        wind_scale = 0.55;
        swirl = vec3<f32>(sin(t * 2.1 + seed * 17.0) * 0.65, 0.0, cos(t * 1.7 + seed * 13.0) * 0.65);
    } else if (kind == 4u) {
        fall_speed = 2.8;
        wind_scale = 0.85;
        swirl = vec3<f32>(0.0, sin(t * 3.0 + seed * 23.0) * 0.4, 0.0);
    }

    let vel = vec3<f32>(u.wind_intensity.x * wind_scale, -fall_speed, u.wind_intensity.z * wind_scale) + swirl;
    var pos = p.pos_seed.xyz + vel * dt;

    let half_xz = max(u.tint_box_half.w, 8.0);
    let half_y = 12.0;
    pos.x = wrap_coord(pos.x, u.camera_pos_time.x, half_xz);
    pos.y = wrap_coord(pos.y, u.camera_pos_time.y + 4.0, half_y);
    pos.z = wrap_coord(pos.z, u.camera_pos_time.z, half_xz);

    p.pos_seed = vec4<f32>(pos, seed);
    particles[idx] = p;
}

@group(1) @binding(0) var<uniform> ru: PrecipUniforms;
@group(1) @binding(1) var<storage, read> rparticles: array<Particle>;
@group(1) @binding(2) var roof_depth_tex: texture_depth_2d;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
};

@vertex
fn vs_precip(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> VsOut {
    var out: VsOut;
    let intensity = clamp(ru.wind_intensity.w, 0.0, 1.0);
    let active_count = u32(f32(arrayLength(&rparticles)) * intensity);
    if (iid >= active_count || intensity <= 0.01) {
        out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        out.uv = vec2<f32>(0.0);
        out.alpha = 0.0;
        return out;
    }

    let p = rparticles[iid];
    let world_pos = p.pos_seed.xyz;

    // Top-down roof occlusion test: discard any particle below an overhead roof/occluder.
    let roof_clip = ru.roof_view_proj * vec4<f32>(world_pos, 1.0);
    let roof_ndc = roof_clip.xyz / max(roof_clip.w, 1.0e-5);
    let roof_uv = vec2<f32>(roof_ndc.x * 0.5 + 0.5, 0.5 - roof_ndc.y * 0.5);
    if (roof_uv.x >= 0.0 && roof_uv.x <= 1.0 && roof_uv.y >= 0.0 && roof_uv.y <= 1.0) {
        let rdims = vec2<f32>(textureDimensions(roof_depth_tex));
        let rpx = vec2<i32>(clamp(roof_uv * rdims, vec2<f32>(0.0), rdims - vec2<f32>(1.0)));
        let occ_depth = textureLoad(roof_depth_tex, rpx, 0);
        if (occ_depth < 0.9999) {
            let roof_top = ru.roof_top_range_pad.x;
            let roof_span = ru.roof_top_range_pad.y;
            let roof_y = roof_top - occ_depth * roof_span;
            if (world_pos.y < roof_y - 0.15) {
                out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
                out.uv = vec2<f32>(0.0);
                out.alpha = 0.0;
                return out;
            }
        }
    }

    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0, -1.0), vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0,  1.0), vec2<f32>(-1.0,  1.0),
    );
    let c = corners[vid];
    let kind = u32(ru.camera_up_kind.w + 0.5);
    var half_w = 0.022;
    var half_h = 0.34;
    var alpha = 0.72;
    if (kind == 2u) {
        half_w = 0.024;
        half_h = 0.36;
        alpha = 0.76;
    } else if (kind == 3u) {
        half_w = 0.036;
        half_h = 0.036;
        alpha = 0.82;
    } else if (kind == 4u) {
        half_w = 0.028;
        half_h = 0.12;
        alpha = 0.42;
    }

    let right = normalize(ru.camera_right_dt.xyz);
    let streak_dir = normalize(vec3<f32>(ru.wind_intensity.x * 0.25, -1.0, ru.wind_intensity.z * 0.25));
    let up = select(-streak_dir, normalize(ru.camera_up_kind.xyz), kind == 3u);
    let vpos = world_pos + right * (c.x * half_w) + up * (c.y * half_h);

    let dist = length(world_pos - ru.camera_pos_time.xyz);
    let dist_fade = smoothstep(0.6, 2.2, dist) * (1.0 - smoothstep(18.0, 28.0, dist));

    out.clip = ru.view_proj * vec4<f32>(vpos, 1.0);
    out.uv = c * 0.5 + vec2<f32>(0.5);
    out.alpha = alpha * dist_fade * intensity;
    return out;
}

@fragment
fn fs_precip(in: VsOut) -> @location(0) vec4<f32> {
    if (in.alpha <= 0.005) {
        discard;
    }
    let d = length((in.uv - vec2<f32>(0.5)) * vec2<f32>(2.0, 2.0));
    let soft = clamp(1.0 - d * d, 0.0, 1.0);
    let a = in.alpha * soft;
    if (a <= 0.004) {
        discard;
    }
    return vec4<f32>(ru.tint_box_half.rgb * a, a);
}
"#;

const BOLT_WGSL: &str = r#"
struct BoltUniforms {
    view_proj: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> bu: BoltUniforms;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) u_edge: f32,
    @location(2) color_hdr: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) u_edge: f32,
    @location(1) color_hdr: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip = bu.view_proj * vec4<f32>(in.position, 1.0);
    out.u_edge = in.u_edge;
    out.color_hdr = in.color_hdr;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let core = exp(-abs(in.u_edge) * 3.5);
    return vec4<f32>(in.color_hdr.rgb * core, 1.0);
}
"#;

const STORM_WALL_WGSL: &str = r#"
struct WeatherFrontGpu {
    center_radius_vis: vec4<f32>,
    tint_strength: vec4<f32>,
    wall_approach_cloud: vec4<f32>,
    approach_tint_pad: vec4<f32>,
};

struct StormWallUniforms {
    inv_view_proj: mat4x4<f32>,
    camera_pos_time: vec4<f32>,
    approach_sky_factor: vec4<f32>,
    flash_color_int: vec4<f32>,
    counts_pad: vec4<u32>,
    fronts: array<WeatherFrontGpu, 16>,
};

@group(0) @binding(0) var<uniform> u: StormWallUniforms;
@group(0) @binding(1) var scene_depth: texture_depth_2d;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let xy = p[vid];
    var out: VsOut;
    out.pos = vec4<f32>(xy, 0.0, 1.0);
    out.uv = vec2<f32>(xy.x * 0.5 + 0.5, 0.5 - xy.y * 0.5);
    return out;
}

fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 += vec3<f32>(dot(p3, p3.yzx + vec3<f32>(33.33)));
    return fract((p3.x + p3.y) * p3.z);
}

fn fbm2(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var a = 0.5;
    // Shift into strictly positive domain and rotate each octave to eliminate axis-aligned steps.
    var q = p + vec2<f32>(128.0, 128.0);
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    for (var i = 0; i < 4; i = i + 1) {
        let fl = floor(q);
        let fr = q - fl;
        let sm = fr * fr * fr * (fr * (fr * 6.0 - 15.0) + 10.0);
        let n00 = hash21(fl);
        let n10 = hash21(fl + vec2<f32>(1.0, 0.0));
        let n01 = hash21(fl + vec2<f32>(0.0, 1.0));
        let n11 = hash21(fl + vec2<f32>(1.0, 1.0));
        v += a * mix(mix(n00, n10, sm.x), mix(n01, n11, sm.x), sm.y);
        q = (rot * q) * 2.02 + vec2<f32>(17.3, 11.7);
        a *= 0.5;
    }
    return v;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(scene_depth));
    let px = vec2<i32>(clamp(in.uv * dims, vec2<f32>(0.0), dims - vec2<f32>(1.0)));
    let d_ndc = textureLoad(scene_depth, px, 0);
    if (d_ndc < 0.9999) {
        // Only apply subtle sky flash bounce on non-sky pixels; storm wall renders on sky.
        let fl = clamp(u.flash_color_int.w * 0.025, 0.0, 0.35);
        if (fl <= 0.001) {
            discard;
        }
        return vec4<f32>(u.flash_color_int.rgb * fl, 0.0);
    }

    let ndc = vec2<f32>(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    let far_clip = u.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    let ray_dir = normalize(far_clip.xyz / max(far_clip.w, 1.0e-5) - u.camera_pos_time.xyz);
    let elev = clamp(ray_dir.y, -0.2, 1.0);

    var wall_col = vec3<f32>(0.0);
    var wall_alpha = 0.0;
    let app_factor = clamp(u.approach_sky_factor.w, 0.0, 1.0);
    let count = select(0u, min(u.counts_pad.x, 16u), app_factor > 0.01);
    let t = u.camera_pos_time.w;

    for (var i = 0u; i < count; i = i + 1u) {
        let f = u.fronts[i];
        let app = max(f.wall_approach_cloud.y, f.tint_strength.w);
        let wall_h = f.wall_approach_cloud.x;
        if (app <= 0.01 || wall_h <= 1.0) {
            continue;
        }
        let to_center = f.center_radius_vis.xy - u.camera_pos_time.xz;
        let dist_c = max(length(to_center), 1.0);
        let dir_c = to_center / dist_c;
        let ray_xz = normalize(ray_dir.xz + vec2<f32>(1.0e-5, 0.0));
        let align = dot(ray_xz, dir_c);
        // Angular half-width of the front disc as seen from the camera (readable from km away).
        let ang_half = clamp(f.center_radius_vis.z / dist_c, 0.10, 0.75);
        let edge_dist = max(dist_c - f.center_radius_vis.z, 120.0);
        let wall_top_elev = clamp(wall_h / (edge_dist + 400.0), 0.05, 0.36);

        let az = atan2(ray_dir.z, ray_dir.x);
        let billow = fbm2(vec2<f32>(az * 9.0 + t * 0.015, elev * 18.0));
        let detail = fbm2(vec2<f32>(az * 22.0 - t * 0.02, elev * 34.0 + 3.1));
        let top_profile = wall_top_elev * (0.72 + 0.55 * billow);
        let horiz_mask = smoothstep(1.0 - ang_half * 1.15, 1.0 - ang_half * 0.30, align);
        let vert_mask = smoothstep(-0.015, 0.018, elev) * (1.0 - smoothstep(top_profile * 0.72, top_profile + 0.02, elev));
        let w = horiz_mask * vert_mask * clamp(app * 1.25, 0.0, 1.0) * clamp(f.wall_approach_cloud.z, 0.3, 1.0);
        if (w > 0.005) {
            // Dark brooding storm base + turbulent anvil body + sunlit silver rim along cloud crest.
            let h_frac = clamp(elev / max(top_profile, 0.02), 0.0, 1.0);
            let dark_base = f.tint_strength.rgb * 0.24;
            let anvil_mid = mix(f.approach_tint_pad.rgb * 0.42, f.tint_strength.rgb * 0.52, detail);
            let crest_rim = mix(f.tint_strength.rgb * 0.95, vec3<f32>(0.88, 0.90, 0.94), 0.45);
            var c = mix(dark_base, anvil_mid, smoothstep(0.12, 0.72, h_frac));
            let rim = smoothstep(0.72, 0.98, h_frac) * smoothstep(0.35, 0.75, billow);
            c = mix(c, crest_rim, rim * 0.55);
            wall_col = mix(wall_col, c, clamp(w * 0.95, 0.0, 0.96));
            wall_alpha = max(wall_alpha, clamp(w * 0.96, 0.0, 0.96));
        }
    }

    // Approach sky colour shift + lightning sky flash.
    if (app_factor > 0.01 && elev > -0.05) {
        let sky_w = app_factor * 0.55 * (1.0 - smoothstep(0.05, 0.85, elev));
        wall_col = mix(wall_col, u.approach_sky_factor.rgb, sky_w);
        wall_alpha = max(wall_alpha, sky_w);
    }
    let flash = clamp(u.flash_color_int.w * 0.14, 0.0, 1.5);
    wall_col += u.flash_color_int.rgb * flash;
    if (wall_alpha <= 0.002 && flash <= 0.002) {
        discard;
    }
    return vec4<f32>(wall_col, wall_alpha);
}
"#;

pub struct WeatherRenderGpu {
    // Top-down roof occlusion depth map (512x512 Depth32Float).
    _roof_depth_tex: wgpu::Texture,
    roof_depth_view: wgpu::TextureView,
    roof_uniform_buf: wgpu::Buffer,
    roof_instance_buf: wgpu::Buffer,
    roof_instance_cap: usize,
    roof_bgl: wgpu::BindGroupLayout,
    roof_bg: wgpu::BindGroup,
    roof_pipe_bindless: wgpu::RenderPipeline,
    roof_pipe_cube: wgpu::RenderPipeline,
    cached_roof_key: Option<(u64, Vec3, bool)>,
    cached_roof_params: (Mat4, f32, f32),
    roof_draws_scratch: Vec<RoofDraw>,
    roof_mats_scratch: Vec<RoofInstanceMatrix>,

    // GPU precipitation compute + instanced streak/flake renderer.
    precip_uniform_buf: wgpu::Buffer,
    _precip_particles_buf: wgpu::Buffer,
    precip_compute_bg: wgpu::BindGroup,
    precip_render_bg: wgpu::BindGroup,
    precip_compute_pipe: wgpu::ComputePipeline,
    precip_hdr_pipe: wgpu::RenderPipeline,
    precip_srgb_pipe: wgpu::RenderPipeline,

    // Procedural 3D lightning bolt geometry renderer.
    bolt_uniform_buf: wgpu::Buffer,
    bolt_vertex_buf: wgpu::Buffer,
    bolt_bg: wgpu::BindGroup,
    bolt_hdr_pipe: wgpu::RenderPipeline,
    bolt_srgb_pipe: wgpu::RenderPipeline,

    // Storm approach volumetric cloud wall pass.
    wall_uniform_buf: wgpu::Buffer,
    wall_bgl: wgpu::BindGroupLayout,
    wall_hdr_pipe: wgpu::RenderPipeline,
    wall_srgb_pipe: wgpu::RenderPipeline,
    cached_wall_bg: Option<(u64, wgpu::BindGroup)>,
}

impl WeatherRenderGpu {
    pub fn new(
        device: &wgpu::Device,
        srgb_format: wgpu::TextureFormat,
        output_format: wgpu::TextureFormat,
    ) -> Self {
        // 1. Roof occlusion depth map.
        let roof_depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-weather-roof-depth"),
            size: wgpu::Extent3d {
                width: ROOF_OCCLUSION_SIZE,
                height: ROOF_OCCLUSION_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let roof_depth_view = roof_depth_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let roof_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-weather-roof-u"),
            size: std::mem::size_of::<RoofDepthUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let roof_instance_cap = 1024usize;
        let roof_instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-weather-roof-inst"),
            size: (roof_instance_cap * std::mem::size_of::<RoofInstanceMatrix>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let roof_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-weather-roof-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let roof_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-weather-roof-bg"),
            layout: &roof_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: roof_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: roof_instance_buf.as_entire_binding(),
                },
            ],
        });
        let roof_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-weather-roof-wgsl"),
            source: wgpu::ShaderSource::Wgsl(ROOF_DEPTH_WGSL.into()),
        });
        let roof_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-weather-roof-pl"),
            bind_group_layouts: &[Some(&roof_bgl)],
            immediate_size: 0,
        });
        let make_roof_pipe = |stride: u64, label: &str| {
            device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&roof_pl),
                vertex: wgpu::VertexState {
                    module: &roof_mod,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: stride,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 0,
                            shader_location: 0,
                        }],
                    })],
                    compilation_options: Default::default(),
                },
                fragment: None,
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let roof_pipe_bindless = make_roof_pipe(
            std::mem::size_of::<crate::pbr::DrawVertex>() as u64,
            "aether-weather-roof-pipe-bindless",
        );
        let roof_pipe_cube = make_roof_pipe(
            std::mem::size_of::<crate::pbr::Vertex>() as u64,
            "aether-weather-roof-pipe-cube",
        );

        // 2. Precipitation compute + render pipelines.
        let mut init_particles = Vec::with_capacity(PRECIP_PARTICLE_COUNT as usize);
        let mut rng = 0x9E37_79B9u32;
        let mut next01 = || -> f32 {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (rng >> 8) as f32 / 16_777_215.0
        };
        for _ in 0..PRECIP_PARTICLE_COUNT {
            init_particles.push(PrecipParticleGpu {
                pos_seed: [
                    (next01() * 2.0 - 1.0) * 18.0,
                    next01() * 24.0 - 4.0,
                    (next01() * 2.0 - 1.0) * 18.0,
                    next01(),
                ],
            });
        }
        let precip_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-weather-precip-u"),
            size: std::mem::size_of::<PrecipUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let precip_particles_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-weather-precip-ssbo"),
            contents: cast_slice(&init_particles),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let precip_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-weather-precip-wgsl"),
            source: wgpu::ShaderSource::Wgsl(PRECIP_WGSL.into()),
        });
        let precip_cbgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-weather-precip-cbgl"),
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
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let precip_compute_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-weather-precip-cbg"),
            layout: &precip_cbgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: precip_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: precip_particles_buf.as_entire_binding(),
                },
            ],
        });
        let precip_cpl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-weather-precip-cpl"),
            bind_group_layouts: &[Some(&precip_cbgl)],
            immediate_size: 0,
        });
        let precip_compute_pipe =
            device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
                label: Some("aether-weather-precip-cs"),
                layout: Some(&precip_cpl),
                module: &precip_mod,
                entry_point: Some("step_precip_cs"),
                compilation_options: Default::default(),
                cache: None,
            });

        let precip_rbgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-weather-precip-rbgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let precip_render_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-weather-precip-rbg"),
            layout: &precip_rbgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: precip_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: precip_particles_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&roof_depth_view),
                },
            ],
        });
        let precip_rpl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-weather-precip-rpl"),
            bind_group_layouts: &[None, Some(&precip_rbgl)],
            immediate_size: 0,
        });
        let make_precip_pipe = |format: wgpu::TextureFormat, label: &str| {
            device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&precip_rpl),
                vertex: wgpu::VertexState {
                    module: &precip_mod,
                    entry_point: Some("vs_precip"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &precip_mod,
                    entry_point: Some("fs_precip"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let precip_hdr_pipe = make_precip_pipe(HDR_FORMAT, "aether-weather-precip-hdr");
        let precip_srgb_pipe = make_precip_pipe(srgb_format, "aether-weather-precip-srgb");

        // 3. Lightning bolt geometry renderer.
        let bolt_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-weather-bolt-u"),
            size: std::mem::size_of::<BoltUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bolt_vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-weather-bolt-vb"),
            size: (MAX_LIGHTNING_VERTS * std::mem::size_of::<BoltVertexGpu>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bolt_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-weather-bolt-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bolt_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-weather-bolt-bg"),
            layout: &bolt_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: bolt_uniform_buf.as_entire_binding(),
            }],
        });
        let bolt_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-weather-bolt-wgsl"),
            source: wgpu::ShaderSource::Wgsl(BOLT_WGSL.into()),
        });
        let bolt_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-weather-bolt-pl"),
            bind_group_layouts: &[Some(&bolt_bgl)],
            immediate_size: 0,
        });
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let make_bolt_pipe = |format: wgpu::TextureFormat, label: &str| {
            device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&bolt_pl),
                vertex: wgpu::VertexState {
                    module: &bolt_mod,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<BoltVertexGpu>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x3,
                                offset: 0,
                                shader_location: 0,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32,
                                offset: 12,
                                shader_location: 1,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x4,
                                offset: 16,
                                shader_location: 2,
                            },
                        ],
                    })],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &bolt_mod,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(additive),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let bolt_hdr_pipe = make_bolt_pipe(HDR_FORMAT, "aether-weather-bolt-hdr");
        let bolt_srgb_pipe = make_bolt_pipe(srgb_format, "aether-weather-bolt-srgb");

        // 4. Storm approach cloud wall overlay pass.
        let wall_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-weather-wall-u"),
            size: std::mem::size_of::<StormWallUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let wall_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-weather-wall-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let wall_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-weather-wall-wgsl"),
            source: wgpu::ShaderSource::Wgsl(STORM_WALL_WGSL.into()),
        });
        let wall_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-weather-wall-pl"),
            bind_group_layouts: &[Some(&wall_bgl)],
            immediate_size: 0,
        });
        let make_wall_pipe = |format: wgpu::TextureFormat, label: &str| {
            device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&wall_pl),
                vertex: wgpu::VertexState {
                    module: &wall_mod,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &wall_mod,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let wall_hdr_pipe = make_wall_pipe(HDR_FORMAT, "aether-weather-wall-hdr");
        let wall_srgb_pipe = make_wall_pipe(output_format, "aether-weather-wall-srgb");

        Self {
            _roof_depth_tex: roof_depth_tex,
            roof_depth_view,
            roof_uniform_buf,
            roof_instance_buf,
            roof_instance_cap,
            roof_bgl,
            roof_bg,
            roof_pipe_bindless,
            roof_pipe_cube,
            cached_roof_key: None,
            cached_roof_params: Self::roof_view_proj(Vec3::ZERO),
            roof_draws_scratch: Vec::new(),
            roof_mats_scratch: Vec::new(),
            precip_uniform_buf,
            _precip_particles_buf: precip_particles_buf,
            precip_compute_bg,
            precip_render_bg,
            precip_compute_pipe,
            precip_hdr_pipe,
            precip_srgb_pipe,
            bolt_uniform_buf,
            bolt_vertex_buf,
            bolt_bg,
            bolt_hdr_pipe,
            bolt_srgb_pipe,
            wall_uniform_buf,
            wall_bgl,
            wall_hdr_pipe,
            wall_srgb_pipe,
            cached_wall_bg: None,
        }
    }

    #[allow(deprecated)]
    pub fn roof_view_proj(eye: Vec3) -> (Mat4, f32, f32) {
        let top_y = eye.y + ROOF_OCCLUSION_TOP_OFFSET_M;
        let span_y = ROOF_OCCLUSION_TOP_OFFSET_M + ROOF_OCCLUSION_BOTTOM_OFFSET_M;
        let view = Mat4::look_at_rh(
            Vec3::new(eye.x, top_y, eye.z),
            Vec3::new(eye.x, eye.y - ROOF_OCCLUSION_BOTTOM_OFFSET_M, eye.z),
            Vec3::NEG_Z,
        );
        let proj = Mat4::orthographic_rh(
            -ROOF_OCCLUSION_HALF_EXTENT_M,
            ROOF_OCCLUSION_HALF_EXTENT_M,
            -ROOF_OCCLUSION_HALF_EXTENT_M,
            ROOF_OCCLUSION_HALF_EXTENT_M,
            0.1,
            span_y,
        );
        (proj * view, top_y, span_y)
    }

    /// Returns true if the cached 512x512 top-down roof-occlusion depth map needs to be re-rendered
    /// (scene geometry generation changed, draw path changed, or camera moved more than 1.5 m).
    pub fn roof_occlusion_needs_update(&self, scene_gen: u64, eye: Vec3, used_bindless: bool) -> bool {
        match self.cached_roof_key {
            None => true,
            Some((g, prev_eye, prev_bindless)) => {
                g != scene_gen || prev_bindless != used_bindless || eye.distance(prev_eye) > 1.5
            }
        }
    }

    pub fn cached_roof_params(&self) -> (Mat4, f32, f32) {
        self.cached_roof_params
    }

    pub fn roof_draws_scratch_mut(&mut self) -> &mut Vec<RoofDraw> {
        &mut self.roof_draws_scratch
    }

    /// Render the top-down orthographic roof-occlusion depth map from `self.roof_draws_scratch`,
    /// reusing internal scratch Vecs and caching the result for subsequent frames.
    #[allow(clippy::too_many_arguments)]
    pub fn render_roof_occlusion_cached(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene_gen: u64,
        eye: Vec3,
        vertex_buf: &wgpu::Buffer,
        index_buf: Option<&wgpu::Buffer>,
    ) -> (Mat4, f32, f32) {
        let used_bindless = index_buf.is_some();
        let (roof_vp, top_y, span_y) = Self::roof_view_proj(eye);
        let u = RoofDepthUniforms {
            roof_view_proj: roof_vp.to_cols_array_2d(),
        };
        queue.write_buffer(&self.roof_uniform_buf, 0, bytes_of(&u));

        let draw_count = self.roof_draws_scratch.len();
        if draw_count > self.roof_instance_cap {
            self.roof_instance_cap = draw_count.next_power_of_two();
            self.roof_instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-weather-roof-inst"),
                size: (self.roof_instance_cap * std::mem::size_of::<RoofInstanceMatrix>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.roof_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-weather-roof-bg"),
                layout: &self.roof_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.roof_uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.roof_instance_buf.as_entire_binding(),
                    },
                ],
            });
        }
        self.roof_mats_scratch.clear();
        if draw_count > 0 {
            self.roof_mats_scratch.extend(
                self.roof_draws_scratch
                    .iter()
                    .map(|(_, _, m)| RoofInstanceMatrix { model: *m }),
            );
            queue.write_buffer(
                &self.roof_instance_buf,
                0,
                cast_slice(&self.roof_mats_scratch),
            );
        }

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aether-weather-roof-occlusion"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.roof_depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            ..Default::default()
        });
        if draw_count > 0 {
            pass.set_bind_group(0, &self.roof_bg, &[]);
            pass.set_vertex_buffer(0, vertex_buf.slice(..));
            if let Some(ib) = index_buf {
                pass.set_pipeline(&self.roof_pipe_bindless);
                pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                for (idx, (base_v, range, _)) in self.roof_draws_scratch.iter().enumerate() {
                    pass.draw_indexed(range.clone(), *base_v, idx as u32..(idx as u32 + 1));
                }
            } else {
                pass.set_pipeline(&self.roof_pipe_cube);
                for (idx, (_, range, _)) in self.roof_draws_scratch.iter().enumerate() {
                    pass.draw(range.clone(), idx as u32..(idx as u32 + 1));
                }
            }
        }
        self.cached_roof_key = Some((scene_gen, eye, used_bindless));
        self.cached_roof_params = (roof_vp, top_y, span_y);
        self.cached_roof_params
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_storm_wall(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        state: &WeatherRenderState,
        vp: Mat4,
        eye: Vec3,
        scene_depth_view: &wgpu::TextureView,
        depth_gen: u64,
        target_view: &wgpu::TextureView,
        is_hdr: bool,
    ) {
        if !(state.approach_factor > 0.01
            || state.sky_flash_intensity > 0.01
            || !state.fronts.is_empty())
        {
            return;
        }
        // Dense local storm fog hides the distant horizon cloud wall and already carries the
        // lightning flash uniformly across sky and fogged geometry; fade out smoothly between
        // 200 m and 60 m camera visibility so distant fogged silhouettes are never backlit by
        // a sky-only pass after froxel fog.
        let horizon_vis = if state.froxel_enabled {
            ((state.camera_visibility_m(eye) - 60.0) / 140.0).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if horizon_vis <= 0.005 {
            return;
        }
        let mut fronts = [WeatherFrontGpu::default(); MAX_WEATHER_FRONTS_GPU];
        let count = state.fronts.len().min(MAX_WEATHER_FRONTS_GPU);
        fronts[..count].copy_from_slice(&state.fronts[..count]);
        let wall_u = StormWallUniformsGpu {
            inv_view_proj: inv_vp_array(vp),
            camera_pos_time: [eye.x, eye.y, eye.z, state.time_s],
            approach_sky_factor: [
                state.approach_sky_tint[0],
                state.approach_sky_tint[1],
                state.approach_sky_tint[2],
                state.approach_factor * horizon_vis,
            ],
            flash_color_int: [
                state.sky_flash_color[0],
                state.sky_flash_color[1],
                state.sky_flash_color[2],
                state.sky_flash_intensity * horizon_vis,
            ],
            counts_pad: [count as u32, 0, 0, 0],
            fronts,
        };
        queue.write_buffer(&self.wall_uniform_buf, 0, bytes_of(&wall_u));
        let needs_rebuild = self
            .cached_wall_bg
            .as_ref()
            .is_none_or(|(g, _)| *g != depth_gen);
        if needs_rebuild {
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-weather-wall-bg"),
                layout: &self.wall_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.wall_uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(scene_depth_view),
                    },
                ],
            });
            self.cached_wall_bg = Some((depth_gen, bg));
        }
        let wall_bg = &self.cached_wall_bg.as_ref().expect("cached wall_bg").1;
        let pipe = if is_hdr {
            &self.wall_hdr_pipe
        } else {
            &self.wall_srgb_pipe
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aether-weather-storm-wall"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            ..Default::default()
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, wall_bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Render camera-following roof-occluded precipitation and procedural 3D lightning bolt geometry.
    /// Intentionally composited *after* the froxel fog pass so nearby camera-local rain/snow
    /// (faded out past 28 m) and high-emissive lightning bolt cores stay crisp and readable inside
    /// dense storm fog.
    #[allow(clippy::too_many_arguments)]
    pub fn execute_overlays(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        state: &WeatherRenderState,
        vp: Mat4,
        eye: Vec3,
        target: Vec3,
        up_hint: Vec3,
        roof_vp: Mat4,
        roof_top_y: f32,
        roof_span_y: f32,
        scene_depth_view: &wgpu::TextureView,
        hdr_target: Option<&wgpu::TextureView>,
        srgb_target: Option<&wgpu::TextureView>,
    ) {
        // 1. Camera-following GPU precipitation (rain, corrosive rain, snow, sand/ash) with roof occlusion.
        if state.precipitation_kind != 0 && state.precipitation_intensity > 0.01 {
            let fwd = (target - eye).try_normalize().unwrap_or(Vec3::NEG_Z);
            let right = fwd.cross(up_hint).try_normalize().unwrap_or(Vec3::X);
            let up = right.cross(fwd).try_normalize().unwrap_or(Vec3::Y);
            let pu = PrecipUniformsGpu {
                view_proj: vp.to_cols_array_2d(),
                roof_view_proj: roof_vp.to_cols_array_2d(),
                camera_pos_time: [eye.x, eye.y, eye.z, state.time_s],
                camera_right_dt: [right.x, right.y, right.z, state.dt_s.clamp(0.0, 0.1)],
                camera_up_kind: [up.x, up.y, up.z, state.precipitation_kind as f32],
                wind_intensity: [
                    state.wind_velocity[0],
                    state.wind_velocity[1],
                    state.wind_velocity[2],
                    state.precipitation_intensity.clamp(0.0, 1.0),
                ],
                tint_box_half: [
                    state.precipitation_tint[0],
                    state.precipitation_tint[1],
                    state.precipitation_tint[2],
                    18.0,
                ],
                roof_top_range_pad: [roof_top_y, roof_span_y, 0.0, 0.0],
            };
            queue.write_buffer(&self.precip_uniform_buf, 0, bytes_of(&pu));
            {
                let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("aether-weather-precip-step"),
                    timestamp_writes: None,
                });
                cpass.set_pipeline(&self.precip_compute_pipe);
                cpass.set_bind_group(0, &self.precip_compute_bg, &[]);
                cpass.dispatch_workgroups(PRECIP_PARTICLE_COUNT.div_ceil(64), 1, 1);
            }
            for (view_opt, pipe) in [
                (hdr_target, &self.precip_hdr_pipe),
                (srgb_target, &self.precip_srgb_pipe),
            ] {
                if let Some(view) = view_opt {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("aether-weather-precip-draw"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                            depth_slice: None,
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: scene_depth_view,
                            depth_ops: None,
                            stencil_ops: None,
                        }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        ..Default::default()
                    });
                    pass.set_pipeline(pipe);
                    pass.set_bind_group(1, &self.precip_render_bg, &[]);
                    pass.draw(0..6, 0..PRECIP_PARTICLE_COUNT);
                }
            }
        }

        // 3. Procedural 3D lightning bolt ribbons.
        if !state.lightning_bolts.is_empty() {
            let mut verts = Vec::new();
            for bolt in &state.lightning_bolts {
                let hdr = [
                    bolt.color[0] * bolt.intensity,
                    bolt.color[1] * bolt.intensity,
                    bolt.color[2] * bolt.intensity,
                    1.0,
                ];
                let half_w = bolt.width_m.max(0.05) * 0.5;
                for &(a_arr, b_arr) in &bolt.segments {
                    if verts.len() + 6 > MAX_LIGHTNING_VERTS {
                        break;
                    }
                    let a = Vec3::from_array(a_arr);
                    let b = Vec3::from_array(b_arr);
                    let dir = (b - a).try_normalize().unwrap_or(Vec3::NEG_Y);
                    let to_cam = (eye - (a + b) * 0.5).try_normalize().unwrap_or(Vec3::Z);
                    let side = dir.cross(to_cam).try_normalize().unwrap_or(Vec3::X) * half_w;
                    let v0 = BoltVertexGpu { position: (a - side).to_array(), u_edge: -1.0, color_hdr: hdr };
                    let v1 = BoltVertexGpu { position: (a + side).to_array(), u_edge:  1.0, color_hdr: hdr };
                    let v2 = BoltVertexGpu { position: (b + side).to_array(), u_edge:  1.0, color_hdr: hdr };
                    let v3 = BoltVertexGpu { position: (b - side).to_array(), u_edge: -1.0, color_hdr: hdr };
                    verts.extend_from_slice(&[v0, v1, v2, v0, v2, v3]);
                }
            }
            if !verts.is_empty() {
                let bu = BoltUniformsGpu {
                    view_proj: vp.to_cols_array_2d(),
                };
                queue.write_buffer(&self.bolt_uniform_buf, 0, bytes_of(&bu));
                queue.write_buffer(&self.bolt_vertex_buf, 0, cast_slice(&verts));
                for (view_opt, pipe) in [
                    (hdr_target, &self.bolt_hdr_pipe),
                    (srgb_target, &self.bolt_srgb_pipe),
                ] {
                    if let Some(view) = view_opt {
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("aether-weather-lightning-bolts"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Load,
                                    store: wgpu::StoreOp::Store,
                                },
                                depth_slice: None,
                            })],
                            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                                view: scene_depth_view,
                                depth_ops: None,
                                stencil_ops: None,
                            }),
                            timestamp_writes: None,
                            occlusion_query_set: None,
                            ..Default::default()
                        });
                        pass.set_pipeline(pipe);
                        pass.set_bind_group(0, &self.bolt_bg, &[]);
                        pass.set_vertex_buffer(0, self.bolt_vertex_buf.slice(..));
                        pass.draw(0..verts.len() as u32, 0..1);
                    }
                }
            }
        }
    }
}
