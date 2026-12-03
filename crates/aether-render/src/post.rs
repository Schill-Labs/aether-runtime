//! Photoreal Post-Processing & Atmospheric Compositor:
//! - Physical Rayleigh/Mie Sky + Ray-Marched Volumetric Cumulus/Stratus Clouds (Beer-Powder + dual-lobe HG)
//! - Global Exponential Height Fog + Local 3D Volumetric Fog Volumes + God-Rays
//! - World-Space Projected Decals (normal-angle fade, albedo/emissive blend)
//! - MirrorDepth SSR + BounceField GI + World-Space Concave Contact AO
//! - Physical Circle-of-Confusion Bokeh Depth of Field (16-tap Golden-Angle Vogel Disk)
//! - Per-Object & Camera Velocity Motion Blur
//! - Dual-Radius Soft-Knee HDR Bloom + RCAS Contrast-Adaptive Sharpening

use bytemuck::{Pod, Zeroable};

pub const MAX_LOCAL_FOG_VOLUMES: usize = 8;
pub const MAX_PROJECTED_DECALS: usize = 64;

/// Localized 3D volumetric fog/mist/smoke/steam volume.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalFogVolume {
    pub center: [f32; 3],
    pub radius: f32,
    pub color: [f32; 3],
    pub density: f32,
}

impl Default for LocalFogVolume {
    fn default() -> Self {
        Self {
            center: [0.0; 3],
            radius: 0.0,
            color: [0.75, 0.80, 0.88],
            density: 0.0,
        }
    }
}

/// World-space projected surface decal (scorch marks, puddles, cracks, moss, mud).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectedDecal {
    pub center: [f32; 3],
    pub radius: f32,
    pub normal: [f32; 3],
    pub opacity: f32,
    pub color: [f32; 3],
    /// Positive values add emissive glow (e.g. molten crack / magic rune); 0 = albedo blend.
    pub emissive: f32,
}

impl Default for ProjectedDecal {
    fn default() -> Self {
        Self {
            center: [0.0; 3],
            radius: 0.0,
            normal: [0.0, 1.0, 0.0],
            opacity: 0.0,
            color: [0.12, 0.10, 0.09],
            emissive: 0.0,
        }
    }
}

/// Volumetric cloud layer configuration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumetricCloudsConfig {
    /// Cloud sky coverage `[0.0, 1.0]` (`0.0` disables ray-marched clouds for zero cost).
    pub coverage: f32,
    /// Optical density multiplier `[0.1, 2.5]`.
    pub density: f32,
    /// Cloud base altitude in meters (default `1400.0`).
    pub altitude_m: f32,
    /// Simulation time in seconds (for wind advection).
    pub time_s: f32,
    /// Wind velocity XZ in m/s.
    pub wind_xz: [f32; 2],
    /// Forward-scattering silver-lining intensity `[0.0, 2.0]`.
    pub silver_lining: f32,
    /// Ray-march steps (`8..=32`, platform budget governor scales this).
    pub steps: u32,
}

impl Default for VolumetricCloudsConfig {
    fn default() -> Self {
        Self {
            coverage: 0.0,
            density: 0.85,
            altitude_m: 1400.0,
            time_s: 0.0,
            wind_xz: [12.0, 6.0],
            silver_lining: 0.85,
            steps: 18,
        }
    }
}

/// Physical Camera Depth of Field, Motion Blur & Tactical Shooter Optics settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CinematicPostConfig {
    /// Focus plane distance in meters.
    pub dof_focus_distance: f32,
    /// Aperture CoC scale in pixels (`0.0` disables Bokeh DoF for zero cost).
    pub dof_aperture: f32,
    /// Shutter-angle motion blur strength `[0.0, 1.0]` (`0.0` disables Motion Blur).
    pub motion_blur_strength: f32,
    /// Maximum motion blur radius in pixels (default `18.0`).
    pub motion_blur_max_px: f32,
    /// Combat damage / suppression crimson peripheral vignette `[0.0, 1.0]` (0 = disabled).
    pub damage_vignette: f32,
    /// Tactical ADS sniper/ACOG circular optic mask + reticle `[0.0, 1.0]` (0 = disabled).
    pub scope_zoom_mask: f32,
    /// PVS-14 night-vision green phosphor + ISO sensor grain `[0.0, 1.0]` (0 = disabled).
    pub night_vision: f32,
    /// FLIR thermal heat-signature ironbow palette `[0.0, 1.0]` (0 = disabled).
    pub thermal_vision: f32,
}

impl Default for CinematicPostConfig {
    fn default() -> Self {
        Self {
            dof_focus_distance: 8.0,
            dof_aperture: 0.0,
            motion_blur_strength: 0.0,
            motion_blur_max_px: 18.0,
            damage_vignette: 0.0,
            scope_zoom_mask: 0.0,
            night_vision: 0.0,
            thermal_vision: 0.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct FogVolumeGpu {
    pub center_radius: [f32; 4],
    pub color_density: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct DecalGpu {
    pub center_radius: [f32; 4],
    pub normal_opacity: [f32; 4],
    pub color_emissive: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct PostVolumesGpu {
    pub fog_volumes: [FogVolumeGpu; MAX_LOCAL_FOG_VOLUMES],
    pub decals: [DecalGpu; MAX_PROJECTED_DECALS],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct PostUniformsV2 {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub prev_view_proj: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
    /// xy = resolution, z = ssr_enabled, w = bounce_enabled
    pub params: [f32; 4],
    /// x = ssr_max_steps, y = ssr_stride_px, z = bounce_radius_px, w = bounce_strength
    pub tune: [f32; 4],
    /// x = rcas_sharpness (0.0..=1.0), y = znear, z = zfar, w = has_motion_tex (0 or 1)
    pub rcas: [f32; 4],
    /// x = fog_density, y = fog_height_falloff, z = bloom_intensity, w = godray_strength
    pub atmosphere: [f32; 4],
    /// rgb = fog_color, w = sun_anisotropy (0.0..0.95)
    pub fog_color: [f32; 4],
    /// xyz = normalized sun direction, w = sun intensity
    pub sun_dir: [f32; 4],
    /// x = cloud_coverage, y = cloud_density, z = cloud_altitude_m, w = cloud_time_s
    pub cloud_params: [f32; 4],
    /// x = wind_x, y = wind_z, z = silver_lining, w = steps
    pub cloud_wind: [f32; 4],
    /// x = dof_focus_dist, y = dof_aperture, z = motion_blur_strength, w = motion_blur_max_px
    pub cinematic: [f32; 4],
    /// x = damage_vignette, y = scope_zoom_mask, z = night_vision, w = thermal_vision
    pub optics: [f32; 4],
    /// x = fog_volume_count, y = decal_count, zw = reserved
    pub volume_counts: [u32; 4],
}

pub const POST_WGSL_V2: &str = r#"
struct FogVolumeGpu {
    center_radius: vec4<f32>,
    color_density: vec4<f32>,
};

struct DecalGpu {
    center_radius: vec4<f32>,
    normal_opacity: vec4<f32>,
    color_emissive: vec4<f32>,
};

struct PostVolumes {
    fog_volumes: array<FogVolumeGpu, 8>,
    decals: array<DecalGpu, 64>,
};

struct AtmosphereUniforms {
    inv_view_proj: mat4x4<f32>,
    camera_pos_exposure: vec4<f32>,
    sun_dir_intensity: vec4<f32>,
    sun_color_radius: vec4<f32>,
    radii_rayleigh_h: vec4<f32>,
    rayleigh_scat_mie_g: vec4<f32>,
    mie_ext_ozone: vec4<f32>,
    ozone_abs_aerial_km: vec4<f32>,
    ground_albedo_aerial_str: vec4<f32>,
    flags_and_fx: vec4<f32>,
    cloud_shadow_bounds: vec4<f32>,
    cloud_params_extra: vec4<f32>,
    cloud_wind_extra: vec4<f32>,
};

struct PostUniforms {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    params: vec4<f32>,
    tune: vec4<f32>,
    rcas: vec4<f32>,
    atmosphere: vec4<f32>,
    fog_color: vec4<f32>,
    sun_dir: vec4<f32>,
    cloud_params: vec4<f32>,
    cloud_wind: vec4<f32>,
    cinematic: vec4<f32>,
    optics: vec4<f32>,
    volume_counts: vec4<u32>,
};

@group(0) @binding(0) var<uniform> post: PostUniforms;
@group(0) @binding(1) var scene_color: texture_2d<f32>;
@group(0) @binding(2) var scene_aux: texture_2d<f32>;
@group(0) @binding(3) var scene_depth: texture_depth_2d;
@group(0) @binding(4) var samp: sampler;
@group(0) @binding(5) var<storage, read> post_volumes: PostVolumes;
@group(0) @binding(6) var scene_motion: texture_2d<f32>;

@group(1) @binding(0) var<uniform> atmos: AtmosphereUniforms;
@group(1) @binding(1) var transmittance_lut: texture_2d<f32>;
@group(1) @binding(2) var sky_view_lut: texture_2d<f32>;
@group(1) @binding(3) var aerial_lut: texture_3d<f32>;
@group(1) @binding(4) var atmos_samp: sampler;
@group(1) @binding(5) var sky_view_samp: sampler;
@group(1) @binding(6) var cloud_shape_lut: texture_3d<f32>;
@group(1) @binding(7) var cloud_detail_lut: texture_3d<f32>;
@group(1) @binding(8) var cloud_noise_samp: sampler;
@group(1) @binding(9) var cloud_shadow_map: texture_2d<f32>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    var out: VsOut;
    out.clip = vec4<f32>(pos[vi], 0.0, 1.0);
    out.uv = vec2<f32>(pos[vi].x * 0.5 + 0.5, 1.0 - (pos[vi].y * 0.5 + 0.5));
    return out;
}

fn world_from_uv_depth(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, depth * 2.0 - 1.0, 1.0);
    let wpos = post.inv_view_proj * ndc;
    return wpos.xyz / max(wpos.w, 1e-6);
}

fn world_from_uv_depth_exact(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, depth, 1.0);
    let wpos = post.inv_view_proj * ndc;
    return wpos.xyz / max(wpos.w, 1e-6);
}

fn linear_eye_depth(d: f32) -> f32 {
    let near = max(post.rcas.y, 0.01);
    let far = max(post.rcas.z, near + 1.0);
    return near * far / max(far - d * (far - near), 1.0e-5);
}

// Fast 3D hash noise & 4-octave FBM for ray-marched volumetric cumulus/stratus clouds.
fn hash31(p_in: vec3<f32>) -> f32 {
    var p = fract(p_in * 0.1031);
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y) * p.z);
}

fn noise3d(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(
            mix(hash31(i + vec3<f32>(0.0, 0.0, 0.0)), hash31(i + vec3<f32>(1.0, 0.0, 0.0)), u.x),
            mix(hash31(i + vec3<f32>(0.0, 1.0, 0.0)), hash31(i + vec3<f32>(1.0, 1.0, 0.0)), u.x),
            u.y,
        ),
        mix(
            mix(hash31(i + vec3<f32>(0.0, 0.0, 1.0)), hash31(i + vec3<f32>(1.0, 0.0, 1.0)), u.x),
            mix(hash31(i + vec3<f32>(0.0, 1.0, 1.0)), hash31(i + vec3<f32>(1.0, 1.0, 1.0)), u.x),
            u.y,
        ),
        u.z,
    );
}

fn aces_tonemap(hdr: vec3<f32>) -> vec3<f32> {
    let c = max(hdr, vec3<f32>(0.0));
    return clamp((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn sample_transmittance_lut(r_km: f32, mu: f32) -> vec3<f32> {
    let r_bot = atmos.radii_rayleigh_h.x;
    let r_top = atmos.radii_rayleigh_h.y;
    let h = sqrt(max(r_top * r_top - r_bot * r_bot, 1.0e-4));
    let rho = sqrt(max(r_km * r_km - r_bot * r_bot, 0.0));
    let disc = max(r_km * r_km * (mu * mu - 1.0) + r_top * r_top, 0.0);
    let d = max(-r_km * mu + sqrt(disc), 0.0);
    let d_min = r_top - r_km;
    let d_max = rho + h;
    let u = clamp((d - d_min) / max(d_max - d_min, 1.0e-5), 0.0, 1.0);
    let v = clamp(rho / h, 0.0, 1.0);
    return textureSampleLevel(transmittance_lut, atmos_samp, vec2<f32>(u, v), 0.0).rgb;
}

fn sample_sky_view_lut(dir: vec3<f32>) -> vec3<f32> {
    let phi = atan2(dir.z, dir.x);
    let u = phi / 6.28318530718 + 0.5;
    let l_ang = asin(clamp(dir.y, -1.0, 1.0));
    let abs_n = sqrt(clamp(abs(l_ang) / 1.57079632679, 0.0, 1.0));
    let v = 0.5 + select(-0.5, 0.5, l_ang >= 0.0) * abs_n;
    return textureSampleLevel(sky_view_lut, sky_view_samp, vec2<f32>(u, clamp(v, 0.001, 0.999)), 0.0).rgb;
}

fn eval_physical_sky(sky_dir: vec3<f32>, sun_d: vec3<f32>) -> vec3<f32> {
    var sky_rad = sample_sky_view_lut(sky_dir);
    let r_cam = atmos.radii_rayleigh_h.x + max(atmos.camera_pos_exposure.y * 0.001, 0.002);
    let sun_cos = dot(sky_dir, sun_d);
    let sun_r = max(atmos.sun_color_radius.w, 0.0015);
    let cos_edge = cos(sun_r);
    let cos_outer = cos(sun_r * 2.2);
    let disk = smoothstep(cos_outer, cos_edge, sun_cos);
    let not_occluded = select(0.0, 1.0, sky_dir.y > -0.02 && sun_d.y > -0.02);
    let sun_tr = sample_transmittance_lut(r_cam, sun_d.y);
    sky_rad += atmos.sun_color_radius.xyz * sun_tr * (atmos.sun_dir_intensity.w * 18.0 * disk * not_occluded);

    let night_w = smoothstep(0.04, -0.14, sun_d.y) * max(atmos.flags_and_fx.y, 0.0);
    if night_w > 0.001 && sky_dir.y > -0.05 {
        let airglow = vec3<f32>(0.006, 0.011, 0.026) * (0.65 + 0.35 * clamp(sky_dir.y, 0.0, 1.0));
        let star_cell = floor(sky_dir * 260.0);
        let sh = fract(sin(dot(star_cell, vec3<f32>(12.9898, 78.233, 37.719))) * 43758.5453);
        let star_p = fract(sky_dir * 260.0) - vec3<f32>(0.5);
        let star_d = length(star_p);
        let star = select(0.0, smoothstep(0.32, 0.04, star_d) * pow(sh, 18.0) * 1.8, sh > 0.962);
        let horiz_fade = smoothstep(-0.02, 0.18, sky_dir.y);
        sky_rad += (airglow + vec3<f32>(0.85, 0.90, 1.0) * star * horiz_fade) * night_w;
    }
    return sky_rad * atmos.camera_pos_exposure.w;
}

fn sample_cloud_shadow(world_xz: vec2<f32>) -> f32 {
    if atmos.cloud_shadow_bounds.w <= 0.5 || atmos.flags_and_fx.z <= 0.001 {
        return 1.0;
    }
    let rel = (world_xz - atmos.cloud_shadow_bounds.xy) / max(atmos.cloud_shadow_bounds.z, 100.0);
    let suv = rel * 0.5 + 0.5;
    if suv.x < 0.0 || suv.x > 1.0 || suv.y < 0.0 || suv.y > 1.0 {
        return 1.0;
    }
    let edge = smoothstep(0.0, 0.08, suv.x) * smoothstep(1.0, 0.92, suv.x)
             * smoothstep(0.0, 0.08, suv.y) * smoothstep(1.0, 0.92, suv.y);
    let tr = textureSampleLevel(cloud_shadow_map, atmos_samp, suv, 0.0).r;
    return mix(1.0, tr, edge * atmos.flags_and_fx.z);
}

fn cloud_density(p_world: vec3<f32>, alt_base: f32, thickness: f32, coverage: f32) -> f32 {
    let h = clamp((p_world.y - alt_base) / thickness, 0.0, 1.0);
    let height_profile = smoothstep(0.0, 0.18, h) * smoothstep(1.0, 0.55, h);
    if height_profile <= 0.001 {
        return 0.0;
    }
    let wind_off = vec3<f32>(post.cloud_wind.x, 0.0, post.cloud_wind.y) * post.cloud_params.w;
    let p_adv = p_world + wind_off;
    let uvw_shape = p_adv * 0.00022;
    let s = textureSampleLevel(cloud_shape_lut, cloud_noise_samp, uvw_shape, 0.0);
    let base_fbm = s.r * 0.62 + s.g * 0.23 + s.b * 0.10 + s.a * 0.05;
    let thresh = mix(0.76, 0.28, clamp(coverage, 0.0, 1.0));
    let base_d = clamp((base_fbm - thresh) / max(1.0 - thresh, 0.12), 0.0, 1.0) * height_profile;
    if base_d <= 0.002 {
        return 0.0;
    }
    let det = textureSampleLevel(cloud_detail_lut, cloud_noise_samp, p_adv * 0.00095, 0.0).a;
    let erode = (1.0 - base_d) * 0.35 * (1.0 - det);
    return max(base_d - erode, 0.0);
}

fn eval_volumetric_clouds(frag_xy: vec2<f32>, sky_dir: vec3<f32>, sun_d: vec3<f32>, sky_hdr: vec3<f32>) -> vec3<f32> {
    if sky_dir.y <= 0.015 {
        return sky_hdr;
    }
    let coverage = clamp(post.cloud_params.x, 0.0, 1.0);
    let density_mul = max(post.cloud_params.y, 0.05);
    let alt_base = max(post.cloud_params.z, 200.0);
    let thickness = alt_base * 0.75;
    let t_start = max((alt_base - post.camera_pos.y) / sky_dir.y, 0.0);
    let t_end = min((alt_base + thickness - post.camera_pos.y) / sky_dir.y, 32000.0);
    if t_end <= t_start {
        return sky_hdr;
    }
    let steps = clamp(i32(post.cloud_wind.w), 8, 32);
    let dt = (t_end - t_start) / f32(steps);
    let cos_s = dot(sky_dir, sun_d);
    // Dual-lobe Henyey-Greenstein phase (strong forward silver lining + back scatter).
    let g1 = 0.78;
    let g2 = -0.22;
    let hg1 = (1.0 - g1 * g1) / (4.0 * 3.14159265 * pow(max(1.0 + g1 * g1 - 2.0 * g1 * cos_s, 0.04), 1.5));
    let hg2 = (1.0 - g2 * g2) / (4.0 * 3.14159265 * pow(max(1.0 + g2 * g2 - 2.0 * g2 * cos_s, 0.06), 1.5));
    let phase = mix(hg2, hg1, 0.76) * (0.65 + post.cloud_wind.z * 0.95);

    let phys_on = atmos.flags_and_fx.x > 0.5;
    let r_cloud = atmos.radii_rayleigh_h.x + (alt_base + 0.5 * thickness) * 0.001;
    let sun_tr = select(vec3<f32>(1.0), sample_transmittance_lut(r_cloud, sun_d.y), phys_on);
    let sun_col = select(
        vec3<f32>(1.15, 1.02, 0.86) * max(post.sun_dir.w, 0.6),
        atmos.sun_color_radius.xyz * sun_tr * max(atmos.sun_dir_intensity.w, 0.0) * 1.45 * atmos.camera_pos_exposure.w,
        phys_on,
    );
    let sky_amb = select(
        mix(vec3<f32>(0.24, 0.30, 0.42), vec3<f32>(0.55, 0.66, 0.84), clamp(sun_d.y * 2.0, 0.0, 1.0)),
        sample_sky_view_lut(vec3<f32>(0.0, 0.45, 0.0)) * atmos.camera_pos_exposure.w * 0.75 + vec3<f32>(0.03, 0.04, 0.06),
        phys_on,
    );

    let ign = fract(52.9829189 * fract(dot(frag_xy + vec2<f32>(atmos.flags_and_fx.w * 5.588238, atmos.flags_and_fx.w * 7.12345), vec2<f32>(0.06711056, 0.00583715))));
    let tap_dists = array<f32, 4>(0.04, 0.12, 0.28, 0.60);

    var transmittance = 1.0;
    var light_accum = vec3<f32>(0.0);
    var weighted_t = 0.0;
    var weight_sum = 0.0;
    for (var i = 0; i < steps; i += 1) {
        let t = t_start + (f32(i) + ign) * dt;
        let p = post.camera_pos.xyz + sky_dir * t;
        let d = cloud_density(p, alt_base, thickness, coverage) * density_mul;
        if d > 0.002 {
            var sun_od = 0.0;
            for (var st = 0; st < 4; st += 1) {
                let d_tap = cloud_density(p + sun_d * (thickness * tap_dists[st]), alt_base, thickness, coverage);
                sun_od += d_tap * (0.28 + 0.32 * f32(st));
            }
            sun_od *= density_mul * 1.45;
            // Multi-octave Beer-Powder dual-scattering approximation.
            let beer = 0.65 * exp(-sun_od) + 0.35 * exp(-sun_od * 0.25);
            let powder = 1.0 - exp(-sun_od * 2.0) * 0.6;
            let sun_scatter = sun_col * (beer * powder * phase);
            let h_norm = clamp((p.y - alt_base) / thickness, 0.0, 1.0);
            let step_rad = sun_scatter + sky_amb * mix(0.55, 1.25, h_norm);
            let step_trans = exp(-d * dt * 0.0024);
            let step_w = transmittance * (1.0 - step_trans);
            light_accum += step_w * step_rad;
            weighted_t += t * step_w;
            weight_sum += step_w;
            transmittance *= step_trans;
            if transmittance < 0.02 {
                break;
            }
        }
    }
    let horizon_fade = smoothstep(0.015, 0.22, sky_dir.y);
    var cloud_final = sky_hdr * transmittance + light_accum;
    if weight_sum > 1.0e-4 {
        let t_mean_km = (weighted_t / weight_sum) * 0.001;
        let aerial_fade = exp(-t_mean_km * 0.014);
        cloud_final = mix(sky_hdr, cloud_final, aerial_fade);
    }
    return mix(sky_hdr, cloud_final, horizon_fade);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(post.params.xy);
    let depth_dims = vec2<f32>(textureDimensions(scene_depth));
    let uv = in.uv;
    let base = textureSampleLevel(scene_color, samp, uv, 0.0);
    let aux = textureSampleLevel(scene_aux, samp, uv, 0.0);
    let depth = textureLoad(scene_depth, vec2<i32>(clamp(uv * depth_dims, vec2<f32>(0.0), depth_dims - 1.0)), 0);

    if (depth >= 0.9999) {
        let phys_on = atmos.flags_and_fx.x > 0.5;
        let clouds_on = post.cloud_params.x > 0.001;
        if (phys_on || (post.atmosphere.x > 0.0001 && post.sun_dir.w > 0.0) || clouds_on) {
            let sky_world = world_from_uv_depth_exact(uv, 0.999);
            let sky_dir = normalize(sky_world - post.camera_pos.xyz);
            let sun_d = normalize(select(vec3<f32>(0.4, 0.85, 0.35), post.sun_dir.xyz, dot(post.sun_dir.xyz, post.sun_dir.xyz) > 0.01));
            var sky_hdr: vec3<f32>;
            if phys_on {
                sky_hdr = eval_physical_sky(sky_dir, sun_d);
            } else {
                let elev = clamp(sky_dir.y, 0.0, 1.0);
                let rayleigh = mix(vec3<f32>(0.58, 0.72, 0.92), vec3<f32>(0.14, 0.34, 0.76), pow(elev, 0.55));
                let cos_s = max(dot(sky_dir, sun_d), 0.0);
                let mie = vec3<f32>(1.0, 0.86, 0.62) * (pow(cos_s, 12.0) * 0.45 + pow(cos_s, 180.0) * 1.8);
                sky_hdr = rayleigh * 1.15 + mie;
            }
            if clouds_on {
                sky_hdr = eval_volumetric_clouds(in.clip.xy, sky_dir, sun_d, sky_hdr);
            }
            return vec4<f32>(aces_tonemap(sky_hdr), 1.0);
        }
        return base;
    }

    let n = normalize(aux.xyz * 2.0 - 1.0);
    let roughness = max(aux.w, 0.04);
    let world = world_from_uv_depth(uv, depth);

    var color = base.rgb;
    let ssr_on = post.params.z > 0.5;
    let bounce_on = post.params.w > 0.5;

    // World-space projected Decals (scorch marks, puddles, cracks, moss, emissive runes).
    let decal_count = min(post.volume_counts.y, 64u);
    if decal_count > 0u {
        let world_exact = world_from_uv_depth_exact(uv, depth);
        for (var di = 0u; di < decal_count; di += 1u) {
            let dec = post_volumes.decals[di];
            let rad = dec.center_radius.w;
            if rad <= 1.0e-4 || dec.normal_opacity.w <= 1.0e-4 {
                continue;
            }
            let diff = world_exact - dec.center_radius.xyz;
            let dist_sq = dot(diff, diff);
            if dist_sq < rad * rad {
                let norm_align = smoothstep(0.25, 0.72, dot(n, normalize(dec.normal_opacity.xyz)));
                let edge_fade = 1.0 - smoothstep(0.55, 1.0, sqrt(dist_sq) / rad);
                let w_dec = clamp(edge_fade * norm_align * dec.normal_opacity.w, 0.0, 1.0);
                if dec.color_emissive.w > 0.001 {
                    color += dec.color_emissive.rgb * (dec.color_emissive.w * w_dec);
                } else {
                    color = mix(color, dec.color_emissive.rgb, w_dec);
                }
            }
        }
    }

    if (bounce_on) {
        let radius = max(post.tune.z, 1.0);
        var bounce = vec3<f32>(0.0);
        var bw = 0.0;
        let taps = array<vec2<f32>, 8>(
            vec2<f32>( 1.0,  0.0),
            vec2<f32>(-1.0,  0.0),
            vec2<f32>( 0.0,  1.0),
            vec2<f32>( 0.0, -1.0),
            vec2<f32>( 0.707,  0.707),
            vec2<f32>(-0.707,  0.707),
            vec2<f32>( 0.707, -0.707),
            vec2<f32>(-0.707, -0.707),
        );
        for (var i = 0; i < 8; i++) {
            let nuv = uv + taps[i] * radius / dims;
            if (nuv.x < 0.0 || nuv.x > 1.0 || nuv.y < 0.0 || nuv.y > 1.0) { continue; }
            let nd = textureLoad(scene_depth, vec2<i32>(clamp(nuv * depth_dims, vec2<f32>(0.0), depth_dims - 1.0)), 0);
            if (nd >= 0.9999) { continue; }
            let sample = textureSampleLevel(scene_color, samp, nuv, 0.0).rgb;
            let w = 1.0 / (1.0 + abs(nd - depth) * 40.0);
            bounce += sample * w;
            bw += w;
        }
        if (bw > 1e-4) {
            let indirect = bounce / bw;
            let kd = mix(0.55, 0.15, 1.0 - roughness);
            color += indirect * post.tune.w * kd;
        }
    }

    if (ssr_on && roughness < 0.62) {
        let v = normalize(post.camera_pos.xyz - world);
        let r = reflect(-v, n);
        let max_steps = i32(post.tune.x);
        let stride_px = max(post.tune.y, 1.0);
        let p0 = world;
        let p1 = world + r * 0.5;
        let c0 = post.view_proj * vec4<f32>(p0, 1.0);
        let c1 = post.view_proj * vec4<f32>(p1, 1.0);
        let s0 = c0.xy / max(c0.w, 1e-5);
        let s1 = c1.xy / max(c1.w, 1e-5);
        var duv = vec2<f32>((s1.x - s0.x) * 0.5, -(s1.y - s0.y) * 0.5);
        let len = length(duv);
        var hit_w = 0.0;
        var hit = vec3<f32>(0.0);
        if (len > 1e-6) {
            duv = normalize(duv) * (stride_px / max(dims.x, dims.y));
            var uv_m = uv;
            var prev_z = depth;
            for (var s = 0; s < max_steps; s++) {
                uv_m += duv;
                if (uv_m.x <= 0.0 || uv_m.x >= 1.0 || uv_m.y <= 0.0 || uv_m.y >= 1.0) { break; }
                let dz = textureLoad(scene_depth, vec2<i32>(clamp(uv_m * depth_dims, vec2<f32>(0.0), depth_dims - 1.0)), 0);
                if (dz < 0.9999 && dz < prev_z - 0.00015) {
                    let refl = textureSampleLevel(scene_color, samp, uv_m, 0.0).rgb;
                    let fade = clamp(1.0 - roughness * 1.7, 0.0, 1.0);
                    let edge = smoothstep(0.0, 0.08, uv_m.x) * smoothstep(1.0, 0.92, uv_m.x)
                             * smoothstep(0.0, 0.08, uv_m.y) * smoothstep(1.0, 0.92, uv_m.y);
                    hit = refl;
                    hit_w = fade * edge * mix(0.35, 0.85, 1.0 - roughness);
                    break;
                }
                prev_z = dz;
            }
        }
        color = mix(color, hit, hit_w);
    }

    // Fast 4-tap checkerboard world-space concave micro-contact AO.
    {
        let px = 1.0 / depth_dims;
        let checker = (u32(in.clip.x) ^ u32(in.clip.y)) & 1u;
        var occl = 0.0;
        let taps_even = array<vec2<f32>, 4>(
            vec2<f32>( 2.5,  0.0), vec2<f32>(-2.5,  0.0),
            vec2<f32>( 0.0,  2.5), vec2<f32>( 0.0, -2.5),
        );
        let taps_odd = array<vec2<f32>, 4>(
            vec2<f32>( 3.0,  3.0), vec2<f32>(-3.0,  3.0),
            vec2<f32>( 3.0, -3.0), vec2<f32>(-3.0, -3.0),
        );
        for (var i = 0; i < 4; i++) {
            let off = select(taps_even[i], taps_odd[i], checker != 0u);
            let nuv = uv + off * px;
            if (nuv.x < 0.0 || nuv.x > 1.0 || nuv.y < 0.0 || nuv.y > 1.0) { continue; }
            let nd = textureLoad(scene_depth, vec2<i32>(clamp(nuv * depth_dims, vec2<f32>(0.0), depth_dims - 1.0)), 0);
            let dz = abs(nd - depth);
            if (nd >= 0.9999 || dz < 1.0e-5 || dz > 0.06) { continue; }
            let n_world = world_from_uv_depth(nuv, nd);
            let diff = n_world - world;
            let dist_sq = dot(diff, diff);
            if (dist_sq > 1.0e-5 && dist_sq < 0.30) {
                let horiz = dot(n, diff * inverseSqrt(dist_sq));
                if (horiz > 0.16) {
                    let falloff = 1.0 - dist_sq / 0.30;
                    occl += smoothstep(0.16, 0.85, horiz) * falloff;
                }
            }
        }
        let shade = clamp(1.0 - (occl * 0.25) * 0.62, 0.56, 1.0);
        color *= shade;
    }

    // Volumetric Cloud Shadow Projection + 3D Aerial Perspective + Exponential Height Fog + God-Rays.
    let world_exact_atmos = world_from_uv_depth_exact(uv, depth);
    let c_shad = sample_cloud_shadow(world_exact_atmos.xz);
    if atmos.cloud_shadow_bounds.w > 0.5 && c_shad < 0.999 {
        color *= mix(1.0, c_shad, 0.72);
    }
    if atmos.flags_and_fx.x > 0.5 && atmos.ground_albedo_aerial_str.w > 0.001 {
        let ap_dist_km = length(world_exact_atmos - post.camera_pos.xyz) * 0.001;
        let ap_max_km = max(atmos.ozone_abs_aerial_km.w, 0.05);
        let ap_slice = sqrt(clamp(ap_dist_km / ap_max_km, 0.0, 1.0));
        let ap_val = textureSampleLevel(aerial_lut, atmos_samp, vec3<f32>(uv, clamp(ap_slice, 0.0, 1.0)), 0.0);
        let ap_w = smoothstep(0.0, 0.025, ap_slice) * clamp(atmos.ground_albedo_aerial_str.w, 0.0, 8.0);
        let ap_tr = mix(1.0, clamp(ap_val.a, 0.0, 1.0), clamp(ap_w, 0.0, 1.0));
        let ap_in_mapped = aces_tonemap(ap_val.rgb * atmos.camera_pos_exposure.w);
        color = color * ap_tr + ap_in_mapped * clamp(ap_w, 0.0, 1.0);
    }

    let fog_density = post.atmosphere.x;
    let fog_vol_count = min(post.volume_counts.x, 8u);
    if (fog_density > 0.0001 || fog_vol_count > 0u) {
        let to_world = world_exact_atmos - post.camera_pos.xyz;
        let dist = length(to_world);
        let ray_dir = to_world / max(dist, 1.0e-4);
        if (fog_density > 0.0001) {
            let height_falloff = max(post.atmosphere.y, 0.01);
            let avg_h = 0.5 * (post.camera_pos.y + world_exact_atmos.y);
            let height_factor = exp(-max(avg_h, 0.0) * height_falloff);
            let fog_dist = max(dist - 3.5, 0.0);
            let fog_amount = clamp(1.0 - exp(-fog_dist * fog_density * height_factor), 0.0, 0.92);
            var inscatter = post.fog_color.rgb;
            let godray = post.atmosphere.w;
            if (godray > 0.001 && post.sun_dir.w > 0.0) {
                let g = clamp(post.fog_color.w, 0.0, 0.92);
                let cos_theta = dot(ray_dir, normalize(post.sun_dir.xyz));
                let phase = (1.0 - g * g) / (4.0 * 3.14159265 * pow(max(1.0 + g * g - 2.0 * g * cos_theta, 0.05), 1.5));
                inscatter += vec3<f32>(1.0, 0.88, 0.68) * phase * godray * c_shad * 0.45;
            }
            color = mix(color, inscatter, fog_amount);
        }
        if (fog_vol_count > 0u) {
            for (var fi = 0u; fi < fog_vol_count; fi += 1u) {
                let fv = post_volumes.fog_volumes[fi];
                let rad = fv.center_radius.w;
                if rad <= 1.0e-4 || fv.color_density.w <= 1.0e-4 {
                    continue;
                }
                let oc = post.camera_pos.xyz - fv.center_radius.xyz;
                let b = dot(oc, ray_dir);
                let c = dot(oc, oc) - rad * rad;
                let disc = b * b - c;
                if disc > 0.0 {
                    let sdisc = sqrt(disc);
                    let t0 = max(-b - sdisc, 0.0);
                    let t1 = min(-b + sdisc, dist);
                    if t1 > t0 {
                        let chord = t1 - t0;
                        let mid = post.camera_pos.xyz + ray_dir * (0.5 * (t0 + t1));
                        let r_norm = clamp(length(mid - fv.center_radius.xyz) / rad, 0.0, 1.0);
                        let soft = (1.0 - r_norm * r_norm);
                        let alpha_v = clamp(1.0 - exp(-chord * fv.color_density.w * soft), 0.0, 0.92);
                        color = mix(color, fv.color_density.rgb, alpha_v);
                    }
                }
            }
        }
    }

    // Physical Bokeh Depth of Field (16-tap Golden-Angle Vogel Disk, zero cost when aperture == 0).
    let dof_aperture = post.cinematic.y;
    if dof_aperture > 0.0001 {
        let eye_d = linear_eye_depth(depth);
        let focus_d = max(post.cinematic.x, 0.2);
        let coc_px = clamp(abs(eye_d - focus_d) / max(eye_d, 0.2) * dof_aperture, 0.0, 14.0);
        if coc_px > 0.20 {
            let color_dims = vec2<f32>(textureDimensions(scene_color));
            let inv_c = 1.0 / max(color_dims, vec2<f32>(1.0));
            var bokeh_sum = color;
            var bokeh_w = 1.0;
            for (var k = 1; k <= 16; k += 1) {
                let r_k = sqrt((f32(k) + 0.5) / 16.5) * coc_px;
                let theta = f32(k) * 2.39996323;
                let off = vec2<f32>(cos(theta), sin(theta)) * r_k * inv_c;
                let suv = clamp(uv + off, vec2<f32>(0.0), vec2<f32>(1.0));
                let sd = textureLoad(scene_depth, vec2<i32>(clamp(suv * depth_dims, vec2<f32>(0.0), depth_dims - 1.0)), 0);
                let s_eye = linear_eye_depth(sd);
                let s_coc = clamp(abs(s_eye - focus_d) / max(s_eye, 0.2) * dof_aperture, 0.0, 14.0);
                // Prevent sharp foreground from leaking into blurry background.
                let fg_ok = select(smoothstep(0.0, coc_px * 0.65, s_coc), 1.0, s_eye >= eye_d - 0.15);
                let sc = textureSampleLevel(scene_color, samp, suv, 0.0).rgb;
                let lum_boost = 1.0 + max(dot(sc, vec3<f32>(0.2126, 0.7152, 0.0722)) - 0.85, 0.0) * 1.5;
                let w = fg_ok * lum_boost;
                bokeh_sum += sc * w;
                bokeh_w += w;
            }
            let dof_blend = smoothstep(0.20, 1.5, coc_px);
            color = mix(color, bokeh_sum / bokeh_w, dof_blend);
        }
    }

    // True Per-Object + Camera Motion Blur (uses temporal RG16F motion G-buffer with 5-tap max-velocity
    // silhouette dilation when bound, falling back cleanly to camera reprojection; zero cost when strength == 0).
    let mb_strength = post.cinematic.z;
    if mb_strength > 0.001 {
        var vel_px = vec2<f32>(0.0);
        if post.rcas.w > 0.5 {
            let mot_dims_u = textureDimensions(scene_motion);
            let mot_dims = vec2<f32>(mot_dims_u);
            let mot_max = vec2<i32>(mot_dims_u) - vec2<i32>(1, 1);
            let mc = vec2<i32>(clamp(uv * mot_dims, vec2<f32>(0.0), mot_dims - 1.0));
            var best_m = textureLoad(scene_motion, mc, 0).xy;
            var best_l2 = dot(best_m, best_m);
            let dil_offs = array<vec2<i32>, 8>(
                vec2<i32>( 3,  0), vec2<i32>(-3,  0),
                vec2<i32>( 0,  3), vec2<i32>( 0, -3),
                vec2<i32>( 8,  0), vec2<i32>(-8,  0),
                vec2<i32>( 0,  8), vec2<i32>( 0, -8),
            );
            for (var k = 0; k < 8; k += 1) {
                let tc = clamp(mc + dil_offs[k], vec2<i32>(0, 0), mot_max);
                let tm = textureLoad(scene_motion, tc, 0).xy;
                let tl2 = dot(tm, tm);
                if tl2 > best_l2 {
                    best_m = tm;
                    best_l2 = tl2;
                }
            }
            vel_px = (best_m / max(mot_dims, vec2<f32>(1.0))) * dims * mb_strength;
        } else {
            let world_exact = world_from_uv_depth_exact(uv, depth);
            let prev_clip = post.prev_view_proj * vec4<f32>(world_exact, 1.0);
            if prev_clip.w > 1.0e-4 {
                let prev_ndc = prev_clip.xy / prev_clip.w;
                let prev_uv = vec2<f32>(prev_ndc.x * 0.5 + 0.5, 0.5 - prev_ndc.y * 0.5);
                vel_px = (prev_uv - uv) * dims * mb_strength;
            }
        }
        let vel_len = length(vel_px);
        let max_r = max(post.cinematic.w, 1.0);
        if vel_len > 0.5 {
            let clamped_vel = vel_px * (min(vel_len, max_r) / vel_len) / dims;
            var mb_sum = color;
            var mb_w = 1.0;
            for (var s = 1; s <= 11; s += 1) {
                let frac = (f32(s) / 11.0) - 0.5;
                let suv = clamp(uv + clamped_vel * frac, vec2<f32>(0.0), vec2<f32>(1.0));
                let sd = textureLoad(scene_depth, vec2<i32>(clamp(suv * depth_dims, vec2<f32>(0.0), depth_dims - 1.0)), 0);
                let w = select(0.55, 1.0, abs(sd - depth) < 0.03 || sd < depth);
                mb_sum += textureSampleLevel(scene_color, samp, suv, 0.0).rgb * w;
                mb_w += w;
            }
            color = mb_sum / mb_w;
        }
    }

    // Dual-radius 12-tap soft-knee HDR highlight Bloom.
    let bloom = post.atmosphere.z;
    if (bloom > 0.001) {
        let color_dims = vec2<f32>(textureDimensions(scene_color));
        let inv_px = 1.0 / max(color_dims, vec2<f32>(1.0));
        let inner_taps = array<vec2<f32>, 4>(
            vec2<f32>( 1.5,  0.0), vec2<f32>(-1.5,  0.0),
            vec2<f32>( 0.0,  1.5), vec2<f32>( 0.0, -1.5),
        );
        var inner_glow = vec3<f32>(0.0);
        for (var bi = 0; bi < 4; bi++) {
            let s = textureSampleLevel(scene_color, samp, clamp(uv + inner_taps[bi] * inv_px, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
            let l = dot(s, vec3<f32>(0.2126, 0.7152, 0.0722));
            let contrib = max(l - 0.84, 0.0) / max(l, 1.0e-4);
            inner_glow += s * contrib;
        }
        let outer_taps = array<vec2<f32>, 8>(
            vec2<f32>( 4.0,  0.0), vec2<f32>(-4.0,  0.0),
            vec2<f32>( 0.0,  4.0), vec2<f32>( 0.0, -4.0),
            vec2<f32>( 2.828,  2.828), vec2<f32>(-2.828,  2.828),
            vec2<f32>( 2.828, -2.828), vec2<f32>(-2.828, -2.828),
        );
        var outer_glow = vec3<f32>(0.0);
        for (var bo = 0; bo < 8; bo++) {
            let s = textureSampleLevel(scene_color, samp, clamp(uv + outer_taps[bo] * inv_px, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
            let l = dot(s, vec3<f32>(0.2126, 0.7152, 0.0722));
            let contrib = max(l - 0.84, 0.0) / max(l, 1.0e-4);
            outer_glow += s * contrib;
        }
        color += ((inner_glow / 4.0) * 0.65 + (outer_glow / 8.0) * 0.35) * bloom;
    }

    // RCAS (Robust Contrast-Adaptive Sharpening).
    let sharpness = clamp(post.rcas.x, 0.0, 1.0);
    if (sharpness > 0.001) {
        let color_dims = vec2<f32>(textureDimensions(scene_color));
        let inv_c = 1.0 / max(color_dims, vec2<f32>(1.0));
        let cn = textureSampleLevel(scene_color, samp, clamp(uv + vec2<f32>(0.0, -inv_c.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
        let cs = textureSampleLevel(scene_color, samp, clamp(uv + vec2<f32>(0.0,  inv_c.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
        let cw = textureSampleLevel(scene_color, samp, clamp(uv + vec2<f32>(-inv_c.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
        let ce = textureSampleLevel(scene_color, samp, clamp(uv + vec2<f32>( inv_c.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
        let mn = min(color, min(min(cn, cs), min(cw, ce)));
        let mx = max(color, max(max(cn, cs), max(cw, ce)));
        let lobe_max = min(mn / max(mx, vec3<f32>(1.0e-4)), (vec3<f32>(1.0) - mx) / max(vec3<f32>(1.0) - mn, vec3<f32>(1.0e-4)));
        let w_rcas = -clamp(min(lobe_max.r, min(lobe_max.g, lobe_max.b)), 0.0, 0.19) * sharpness;
        let sharpened = (color + w_rcas * (cn + cs + cw + ce)) / (1.0 + 4.0 * w_rcas);
        color = clamp(sharpened, mn * 0.88, mx * 1.12 + 0.01);
    }

    // Tactical Shooter Optics & Combat Post FX (damage vignette, ADS scope reticle, NVG, FLIR thermal).
    let dmg_v = clamp(post.optics.x, 0.0, 1.0);
    let scope_m = clamp(post.optics.y, 0.0, 1.0);
    let nvg = clamp(post.optics.z, 0.0, 1.0);
    let therm = clamp(post.optics.w, 0.0, 1.0);
    if nvg > 0.001 {
        let lum = dot(color, vec3<f32>(0.2126, 0.7152, 0.0722));
        let grain = fract(sin(dot(in.clip.xy + vec2<f32>(post.cloud_params.w * 13.7, 7.3), vec2<f32>(12.9898, 78.233))) * 43758.5453) - 0.5;
        let amp = clamp(pow(max(lum * 3.8 + 0.04, 0.0), 0.72) + grain * 0.075, 0.0, 1.0);
        let nvg_col = vec3<f32>(amp * 0.22, amp * 1.0, amp * 0.34);
        color = mix(color, nvg_col, nvg);
    }
    if therm > 0.001 {
        let lum = clamp(dot(color, vec3<f32>(0.299, 0.587, 0.114)) * 1.35, 0.0, 1.0);
        let cold = vec3<f32>(0.04, 0.06, 0.22);
        let mid = vec3<f32>(0.78, 0.14, 0.36);
        let hot = vec3<f32>(1.0, 0.96, 0.72);
        let therm_col = select(
            mix(cold, mid, lum * 2.0),
            mix(mid, hot, (lum - 0.5) * 2.0),
            lum > 0.5,
        );
        color = mix(color, therm_col, therm);
    }
    if dmg_v > 0.001 {
        let p = (uv - vec2<f32>(0.5)) * 2.0;
        let r2 = dot(p, p);
        let vig = smoothstep(0.35, 1.35, r2) * dmg_v;
        color = mix(color, vec3<f32>(0.68, 0.03, 0.03), vig * 0.65);
    }
    if scope_m > 0.001 {
        let aspect = dims.x / max(dims.y, 1.0);
        let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5);
        let r = length(p);
        let rim = smoothstep(0.41, 0.44, r);
        let cross_h = smoothstep(0.0022, 0.0008, abs(p.y)) * step(0.015, abs(p.x)) * step(abs(p.x), 0.36);
        let cross_v = smoothstep(0.0022, 0.0008, abs(p.x)) * step(0.015, abs(p.y)) * step(abs(p.y), 0.36);
        let center_dot = smoothstep(0.0045, 0.0020, r);
        let reticle = clamp(cross_h + cross_v, 0.0, 1.0);
        var scoped = color * (1.0 - reticle * 0.85);
        scoped = mix(scoped, vec3<f32>(1.0, 0.12, 0.08), center_dot * 0.9);
        scoped *= (1.0 - rim * 0.96);
        color = mix(color, scoped, scope_m);
    }

    return vec4<f32>(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
"#;

/// Low-VGPR fast-path post compositor (100% SM warp occupancy at 4K when clouds, local fog volumes,
/// decals, DoF, and motion blur are inactive). Shares the exact same `PostUniformsV2` bind group.
pub const POST_WGSL_LEAN: &str = r#"
struct AtmosphereUniforms {
    inv_view_proj: mat4x4<f32>,
    camera_pos_exposure: vec4<f32>,
    sun_dir_intensity: vec4<f32>,
    sun_color_radius: vec4<f32>,
    radii_rayleigh_h: vec4<f32>,
    rayleigh_scat_mie_g: vec4<f32>,
    mie_ext_ozone: vec4<f32>,
    ozone_abs_aerial_km: vec4<f32>,
    ground_albedo_aerial_str: vec4<f32>,
    flags_and_fx: vec4<f32>,
    cloud_shadow_bounds: vec4<f32>,
    cloud_params_extra: vec4<f32>,
    cloud_wind_extra: vec4<f32>,
};

struct PostUniforms {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    params: vec4<f32>,
    tune: vec4<f32>,
    rcas: vec4<f32>,
    atmosphere: vec4<f32>,
    fog_color: vec4<f32>,
    sun_dir: vec4<f32>,
    cloud_params: vec4<f32>,
    cloud_wind: vec4<f32>,
    cinematic: vec4<f32>,
    optics: vec4<f32>,
    volume_counts: vec4<u32>,
};

@group(0) @binding(0) var<uniform> post: PostUniforms;
@group(0) @binding(1) var scene_color: texture_2d<f32>;
@group(0) @binding(2) var scene_aux: texture_2d<f32>;
@group(0) @binding(3) var scene_depth: texture_depth_2d;
@group(0) @binding(4) var samp: sampler;

@group(1) @binding(0) var<uniform> atmos: AtmosphereUniforms;
@group(1) @binding(1) var transmittance_lut: texture_2d<f32>;
@group(1) @binding(2) var sky_view_lut: texture_2d<f32>;
@group(1) @binding(3) var aerial_lut: texture_3d<f32>;
@group(1) @binding(4) var atmos_samp: sampler;
@group(1) @binding(5) var sky_view_samp: sampler;
@group(1) @binding(9) var cloud_shadow_map: texture_2d<f32>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    var out: VsOut;
    out.clip = vec4<f32>(pos[vi], 0.0, 1.0);
    out.uv = vec2<f32>(pos[vi].x * 0.5 + 0.5, 1.0 - (pos[vi].y * 0.5 + 0.5));
    return out;
}

fn world_from_uv_depth(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, depth * 2.0 - 1.0, 1.0);
    let wpos = post.inv_view_proj * ndc;
    return wpos.xyz / max(wpos.w, 1e-6);
}

fn world_from_uv_depth_exact(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, depth, 1.0);
    let wpos = post.inv_view_proj * ndc;
    return wpos.xyz / max(wpos.w, 1e-6);
}

fn aces_tonemap(hdr: vec3<f32>) -> vec3<f32> {
    let c = max(hdr, vec3<f32>(0.0));
    return clamp((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn sample_transmittance_lut(r_km: f32, mu: f32) -> vec3<f32> {
    let r_bot = atmos.radii_rayleigh_h.x;
    let r_top = atmos.radii_rayleigh_h.y;
    let h = sqrt(max(r_top * r_top - r_bot * r_bot, 1.0e-4));
    let rho = sqrt(max(r_km * r_km - r_bot * r_bot, 0.0));
    let disc = max(r_km * r_km * (mu * mu - 1.0) + r_top * r_top, 0.0);
    let d = max(-r_km * mu + sqrt(disc), 0.0);
    let d_min = r_top - r_km;
    let d_max = rho + h;
    let u = clamp((d - d_min) / max(d_max - d_min, 1.0e-5), 0.0, 1.0);
    let v = clamp(rho / h, 0.0, 1.0);
    return textureSampleLevel(transmittance_lut, atmos_samp, vec2<f32>(u, v), 0.0).rgb;
}

fn sample_sky_view_lut(dir: vec3<f32>) -> vec3<f32> {
    let phi = atan2(dir.z, dir.x);
    let u = phi / 6.28318530718 + 0.5;
    let l_ang = asin(clamp(dir.y, -1.0, 1.0));
    let abs_n = sqrt(clamp(abs(l_ang) / 1.57079632679, 0.0, 1.0));
    let v = 0.5 + select(-0.5, 0.5, l_ang >= 0.0) * abs_n;
    return textureSampleLevel(sky_view_lut, sky_view_samp, vec2<f32>(u, clamp(v, 0.001, 0.999)), 0.0).rgb;
}

fn eval_physical_sky(sky_dir: vec3<f32>, sun_d: vec3<f32>) -> vec3<f32> {
    var sky_rad = sample_sky_view_lut(sky_dir);
    let r_cam = atmos.radii_rayleigh_h.x + max(atmos.camera_pos_exposure.y * 0.001, 0.002);
    let sun_cos = dot(sky_dir, sun_d);
    let sun_r = max(atmos.sun_color_radius.w, 0.0015);
    let cos_edge = cos(sun_r);
    let cos_outer = cos(sun_r * 2.2);
    let disk = smoothstep(cos_outer, cos_edge, sun_cos);
    let not_occluded = select(0.0, 1.0, sky_dir.y > -0.02 && sun_d.y > -0.02);
    let sun_tr = sample_transmittance_lut(r_cam, sun_d.y);
    sky_rad += atmos.sun_color_radius.xyz * sun_tr * (atmos.sun_dir_intensity.w * 18.0 * disk * not_occluded);

    let night_w = smoothstep(0.04, -0.14, sun_d.y) * max(atmos.flags_and_fx.y, 0.0);
    if night_w > 0.001 && sky_dir.y > -0.05 {
        let airglow = vec3<f32>(0.006, 0.011, 0.026) * (0.65 + 0.35 * clamp(sky_dir.y, 0.0, 1.0));
        let star_cell = floor(sky_dir * 260.0);
        let sh = fract(sin(dot(star_cell, vec3<f32>(12.9898, 78.233, 37.719))) * 43758.5453);
        let star_p = fract(sky_dir * 260.0) - vec3<f32>(0.5);
        let star_d = length(star_p);
        let star = select(0.0, smoothstep(0.32, 0.04, star_d) * pow(sh, 18.0) * 1.8, sh > 0.962);
        let horiz_fade = smoothstep(-0.02, 0.18, sky_dir.y);
        sky_rad += (airglow + vec3<f32>(0.85, 0.90, 1.0) * star * horiz_fade) * night_w;
    }
    return sky_rad * atmos.camera_pos_exposure.w;
}

fn sample_cloud_shadow(world_xz: vec2<f32>) -> f32 {
    if atmos.cloud_shadow_bounds.w <= 0.5 || atmos.flags_and_fx.z <= 0.001 {
        return 1.0;
    }
    let rel = (world_xz - atmos.cloud_shadow_bounds.xy) / max(atmos.cloud_shadow_bounds.z, 100.0);
    let suv = rel * 0.5 + 0.5;
    if suv.x < 0.0 || suv.x > 1.0 || suv.y < 0.0 || suv.y > 1.0 {
        return 1.0;
    }
    let edge = smoothstep(0.0, 0.08, suv.x) * smoothstep(1.0, 0.92, suv.x)
             * smoothstep(0.0, 0.08, suv.y) * smoothstep(1.0, 0.92, suv.y);
    let tr = textureSampleLevel(cloud_shadow_map, atmos_samp, suv, 0.0).r;
    return mix(1.0, tr, edge * atmos.flags_and_fx.z);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(post.params.xy);
    let depth_dims = vec2<f32>(textureDimensions(scene_depth));
    let uv = in.uv;
    let base = textureSampleLevel(scene_color, samp, uv, 0.0);
    let aux = textureSampleLevel(scene_aux, samp, uv, 0.0);
    let depth = textureLoad(scene_depth, vec2<i32>(clamp(uv * depth_dims, vec2<f32>(0.0), depth_dims - 1.0)), 0);

    if (depth >= 0.9999) {
        let phys_on = atmos.flags_and_fx.x > 0.5;
        if (phys_on || (post.atmosphere.x > 0.0001 && post.sun_dir.w > 0.0)) {
            let sky_world = world_from_uv_depth_exact(uv, 0.999);
            let sky_dir = normalize(sky_world - post.camera_pos.xyz);
            let sun_d = normalize(select(vec3<f32>(0.4, 0.85, 0.35), post.sun_dir.xyz, dot(post.sun_dir.xyz, post.sun_dir.xyz) > 0.01));
            var sky_hdr: vec3<f32>;
            if phys_on {
                sky_hdr = eval_physical_sky(sky_dir, sun_d);
            } else {
                let elev = clamp(sky_dir.y, 0.0, 1.0);
                let rayleigh = mix(vec3<f32>(0.58, 0.72, 0.92), vec3<f32>(0.14, 0.34, 0.76), pow(elev, 0.55));
                let cos_s = max(dot(sky_dir, sun_d), 0.0);
                let mie = vec3<f32>(1.0, 0.86, 0.62) * (pow(cos_s, 12.0) * 0.45 + pow(cos_s, 180.0) * 1.8);
                sky_hdr = rayleigh * 1.15 + mie;
            }
            return vec4<f32>(aces_tonemap(sky_hdr), 1.0);
        }
        return base;
    }

    let n = normalize(aux.xyz * 2.0 - 1.0);
    let roughness = max(aux.w, 0.04);
    let world = world_from_uv_depth(uv, depth);
    var color = base.rgb;
    let ssr_on = post.params.z > 0.5;
    let bounce_on = post.params.w > 0.5;

    if (bounce_on) {
        let radius = max(post.tune.z, 1.0);
        var bounce = vec3<f32>(0.0);
        var bw = 0.0;
        let taps = array<vec2<f32>, 8>(
            vec2<f32>( 1.0,  0.0), vec2<f32>(-1.0,  0.0),
            vec2<f32>( 0.0,  1.0), vec2<f32>( 0.0, -1.0),
            vec2<f32>( 0.707,  0.707), vec2<f32>(-0.707,  0.707),
            vec2<f32>( 0.707, -0.707), vec2<f32>(-0.707, -0.707),
        );
        for (var i = 0; i < 8; i++) {
            let nuv = uv + taps[i] * radius / dims;
            if (nuv.x < 0.0 || nuv.x > 1.0 || nuv.y < 0.0 || nuv.y > 1.0) { continue; }
            let nd = textureLoad(scene_depth, vec2<i32>(clamp(nuv * depth_dims, vec2<f32>(0.0), depth_dims - 1.0)), 0);
            if (nd >= 0.9999) { continue; }
            let sample = textureSampleLevel(scene_color, samp, nuv, 0.0).rgb;
            let w = 1.0 / (1.0 + abs(nd - depth) * 40.0);
            bounce += sample * w;
            bw += w;
        }
        if (bw > 1e-4) {
            let indirect = bounce / bw;
            let kd = mix(0.55, 0.15, 1.0 - roughness);
            color += indirect * post.tune.w * kd;
        }
    }

    if (ssr_on && roughness < 0.62) {
        let v = normalize(post.camera_pos.xyz - world);
        let r = reflect(-v, n);
        let max_steps = i32(post.tune.x);
        let stride_px = max(post.tune.y, 1.0);
        let p0 = world;
        let p1 = world + r * 0.5;
        let c0 = post.view_proj * vec4<f32>(p0, 1.0);
        let c1 = post.view_proj * vec4<f32>(p1, 1.0);
        let s0 = c0.xy / max(c0.w, 1e-5);
        let s1 = c1.xy / max(c1.w, 1e-5);
        var duv = vec2<f32>((s1.x - s0.x) * 0.5, -(s1.y - s0.y) * 0.5);
        let len = length(duv);
        var hit_w = 0.0;
        var hit = vec3<f32>(0.0);
        if (len > 1e-6) {
            duv = normalize(duv) * (stride_px / max(dims.x, dims.y));
            var uv_m = uv;
            var prev_z = depth;
            for (var s = 0; s < max_steps; s++) {
                uv_m += duv;
                if (uv_m.x <= 0.0 || uv_m.x >= 1.0 || uv_m.y <= 0.0 || uv_m.y >= 1.0) { break; }
                let dz = textureLoad(scene_depth, vec2<i32>(clamp(uv_m * depth_dims, vec2<f32>(0.0), depth_dims - 1.0)), 0);
                if (dz < 0.9999 && dz < prev_z - 0.00015) {
                    let refl = textureSampleLevel(scene_color, samp, uv_m, 0.0).rgb;
                    let fade = clamp(1.0 - roughness * 1.7, 0.0, 1.0);
                    let edge = smoothstep(0.0, 0.08, uv_m.x) * smoothstep(1.0, 0.92, uv_m.x)
                             * smoothstep(0.0, 0.08, uv_m.y) * smoothstep(1.0, 0.92, uv_m.y);
                    hit = refl;
                    hit_w = fade * edge * mix(0.35, 0.85, 1.0 - roughness);
                    break;
                }
                prev_z = dz;
            }
        }
        color = mix(color, hit, hit_w);
    }

    // Fast 4-tap checkerboard world-space concave micro-contact AO.
    {
        let px = 1.0 / depth_dims;
        let checker = (u32(in.clip.x) ^ u32(in.clip.y)) & 1u;
        var occl = 0.0;
        let taps_even = array<vec2<f32>, 4>(
            vec2<f32>( 2.5,  0.0), vec2<f32>(-2.5,  0.0),
            vec2<f32>( 0.0,  2.5), vec2<f32>( 0.0, -2.5),
        );
        let taps_odd = array<vec2<f32>, 4>(
            vec2<f32>( 3.0,  3.0), vec2<f32>(-3.0,  3.0),
            vec2<f32>( 3.0, -3.0), vec2<f32>(-3.0, -3.0),
        );
        for (var i = 0; i < 4; i++) {
            let off = select(taps_even[i], taps_odd[i], checker != 0u);
            let nuv = uv + off * px;
            if (nuv.x < 0.0 || nuv.x > 1.0 || nuv.y < 0.0 || nuv.y > 1.0) { continue; }
            let nd = textureLoad(scene_depth, vec2<i32>(clamp(nuv * depth_dims, vec2<f32>(0.0), depth_dims - 1.0)), 0);
            let dz = abs(nd - depth);
            if (nd >= 0.9999 || dz < 1.0e-5 || dz > 0.06) { continue; }
            let n_world = world_from_uv_depth(nuv, nd);
            let diff = n_world - world;
            let dist_sq = dot(diff, diff);
            if (dist_sq > 1.0e-5 && dist_sq < 0.30) {
                let horiz = dot(n, diff * inverseSqrt(dist_sq));
                if (horiz > 0.16) {
                    let falloff = 1.0 - dist_sq / 0.30;
                    occl += smoothstep(0.16, 0.85, horiz) * falloff;
                }
            }
        }
        let shade = clamp(1.0 - (occl * 0.25) * 0.62, 0.56, 1.0);
        color *= shade;
    }

    let world_exact_atmos = world_from_uv_depth_exact(uv, depth);
    let c_shad = sample_cloud_shadow(world_exact_atmos.xz);
    if atmos.cloud_shadow_bounds.w > 0.5 && c_shad < 0.999 {
        color *= mix(1.0, c_shad, 0.72);
    }
    if atmos.flags_and_fx.x > 0.5 && atmos.ground_albedo_aerial_str.w > 0.001 {
        let ap_dist_km = length(world_exact_atmos - post.camera_pos.xyz) * 0.001;
        let ap_max_km = max(atmos.ozone_abs_aerial_km.w, 0.05);
        let ap_slice = sqrt(clamp(ap_dist_km / ap_max_km, 0.0, 1.0));
        let ap_val = textureSampleLevel(aerial_lut, atmos_samp, vec3<f32>(uv, clamp(ap_slice, 0.0, 1.0)), 0.0);
        let ap_w = smoothstep(0.0, 0.025, ap_slice) * clamp(atmos.ground_albedo_aerial_str.w, 0.0, 8.0);
        let ap_tr = mix(1.0, clamp(ap_val.a, 0.0, 1.0), clamp(ap_w, 0.0, 1.0));
        let ap_in_mapped = aces_tonemap(ap_val.rgb * atmos.camera_pos_exposure.w);
        color = color * ap_tr + ap_in_mapped * clamp(ap_w, 0.0, 1.0);
    }

    let fog_density = post.atmosphere.x;
    if (fog_density > 0.0001) {
        let to_world = world_exact_atmos - post.camera_pos.xyz;
        let dist = length(to_world);
        let height_falloff = max(post.atmosphere.y, 0.01);
        let avg_h = 0.5 * (post.camera_pos.y + world_exact_atmos.y);
        let height_factor = exp(-max(avg_h, 0.0) * height_falloff);
        let fog_dist = max(dist - 3.5, 0.0);
        let fog_amount = clamp(1.0 - exp(-fog_dist * fog_density * height_factor), 0.0, 0.92);
        var inscatter = post.fog_color.rgb;
        let godray = post.atmosphere.w;
        if (godray > 0.001 && post.sun_dir.w > 0.0) {
            let ray_dir = to_world / max(dist, 1.0e-4);
            let g = clamp(post.fog_color.w, 0.0, 0.92);
            let cos_theta = dot(ray_dir, normalize(post.sun_dir.xyz));
            let phase = (1.0 - g * g) / (4.0 * 3.14159265 * pow(max(1.0 + g * g - 2.0 * g * cos_theta, 0.05), 1.5));
            inscatter += vec3<f32>(1.0, 0.88, 0.68) * phase * godray * c_shad * 0.45;
        }
        color = mix(color, inscatter, fog_amount);
    }

    let bloom = post.atmosphere.z;
    if (bloom > 0.001) {
        let color_dims = vec2<f32>(textureDimensions(scene_color));
        let inv_px = 1.0 / max(color_dims, vec2<f32>(1.0));
        let inner_taps = array<vec2<f32>, 4>(
            vec2<f32>( 1.5,  0.0), vec2<f32>(-1.5,  0.0),
            vec2<f32>( 0.0,  1.5), vec2<f32>( 0.0, -1.5),
        );
        var inner_glow = vec3<f32>(0.0);
        for (var bi = 0; bi < 4; bi++) {
            let s = textureSampleLevel(scene_color, samp, clamp(uv + inner_taps[bi] * inv_px, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
            let l = dot(s, vec3<f32>(0.2126, 0.7152, 0.0722));
            let contrib = max(l - 0.84, 0.0) / max(l, 1.0e-4);
            inner_glow += s * contrib;
        }
        let outer_taps = array<vec2<f32>, 8>(
            vec2<f32>( 4.0,  0.0), vec2<f32>(-4.0,  0.0),
            vec2<f32>( 0.0,  4.0), vec2<f32>( 0.0, -4.0),
            vec2<f32>( 2.828,  2.828), vec2<f32>(-2.828,  2.828),
            vec2<f32>( 2.828, -2.828), vec2<f32>(-2.828, -2.828),
        );
        var outer_glow = vec3<f32>(0.0);
        for (var bo = 0; bo < 8; bo++) {
            let s = textureSampleLevel(scene_color, samp, clamp(uv + outer_taps[bo] * inv_px, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
            let l = dot(s, vec3<f32>(0.2126, 0.7152, 0.0722));
            let contrib = max(l - 0.84, 0.0) / max(l, 1.0e-4);
            outer_glow += s * contrib;
        }
        color += ((inner_glow / 4.0) * 0.65 + (outer_glow / 8.0) * 0.35) * bloom;
    }

    let sharpness = clamp(post.rcas.x, 0.0, 1.0);
    if (sharpness > 0.001) {
        let color_dims = vec2<f32>(textureDimensions(scene_color));
        let inv_c = 1.0 / max(color_dims, vec2<f32>(1.0));
        let cn = textureSampleLevel(scene_color, samp, clamp(uv + vec2<f32>(0.0, -inv_c.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
        let cs = textureSampleLevel(scene_color, samp, clamp(uv + vec2<f32>(0.0,  inv_c.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
        let cw = textureSampleLevel(scene_color, samp, clamp(uv + vec2<f32>(-inv_c.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
        let ce = textureSampleLevel(scene_color, samp, clamp(uv + vec2<f32>( inv_c.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
        let mn = min(color, min(min(cn, cs), min(cw, ce)));
        let mx = max(color, max(max(cn, cs), max(cw, ce)));
        let lobe_max = min(mn / max(mx, vec3<f32>(1.0e-4)), (vec3<f32>(1.0) - mx) / max(vec3<f32>(1.0) - mn, vec3<f32>(1.0e-4)));
        let w_rcas = -clamp(min(lobe_max.r, min(lobe_max.g, lobe_max.b)), 0.0, 0.19) * sharpness;
        let sharpened = (color + w_rcas * (cn + cs + cw + ce)) / (1.0 + 4.0 * w_rcas);
        color = clamp(sharpened, mn * 0.88, mx * 1.12 + 0.01);
    }

    return vec4<f32>(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
"#;
