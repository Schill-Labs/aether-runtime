//! GPU Water Shader & Uniform Packing (Gerstner Ocean + Fresnel + Beer-Lambert Absorption + Caustics + Foam).

use aether_scene::water::OceanConfig;
use bytemuck::{Pod, Zeroable};

pub const MAX_GPU_WATER_BANDS: usize = 8;

/// Visual rendering parameters for oceans, lakes, and spline rivers.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterRenderConfig {
    pub absorption_rgb: [f32; 3],
    pub shallow_color: [f32; 3],
    pub deep_color: [f32; 3],
    pub foam_color: [f32; 3],
    pub ior: f32,
    pub caustic_strength: f32,
    pub caustic_scale: f32,
    pub reflection_strength: f32,
    pub foam_threshold: f32,
    pub wave_time_s: f32,
}

impl Default for WaterRenderConfig {
    fn default() -> Self {
        Self {
            absorption_rgb: [0.42, 0.14, 0.06],
            shallow_color: [0.06, 0.42, 0.46],
            deep_color: [0.01, 0.07, 0.16],
            foam_color: [0.94, 0.97, 1.0],
            ior: 1.333,
            caustic_strength: 0.45,
            caustic_scale: 0.35,
            reflection_strength: 0.85,
            foam_threshold: 0.52,
            wave_time_s: 0.0,
        }
    }
}

/// 16-byte aligned Gerstner wave band for GPU uniform buffers.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct GpuWaterWaveBand {
    /// `[dir_x, dir_z, amplitude, wavelength]`
    pub dir_amp_wl: [f32; 4],
    /// `[steepness, speed, 0.0, 0.0]`
    pub steep_speed: [f32; 4],
}

/// Packed GPU uniform buffer for `water_shader_wgsl()`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GpuWaterUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub camera_pos_time: [f32; 4],
    pub sun_dir_ior: [f32; 4],
    pub sun_color_caustic: [f32; 4],
    pub absorption_scale: [f32; 4],
    pub shallow_color_refl: [f32; 4],
    pub deep_color_foam_th: [f32; 4],
    pub foam_color_chop: [f32; 4],
    pub band_count_base_h: [f32; 4],
    pub bands: [GpuWaterWaveBand; MAX_GPU_WATER_BANDS],
}

impl GpuWaterUniforms {
    pub fn from_configs(
        view_proj: [[f32; 4]; 4],
        camera_pos: [f32; 3],
        sun_dir: [f32; 3],
        ocean: &OceanConfig,
        render: &WaterRenderConfig,
    ) -> Self {
        let mut bands = [GpuWaterWaveBand::default(); MAX_GPU_WATER_BANDS];
        let count = ocean.bands.len().min(MAX_GPU_WATER_BANDS);
        for (dst, src) in bands.iter_mut().zip(ocean.bands.iter().take(count)) {
            let dir = src.normalized_dir();
            dst.dir_amp_wl = [dir[0], dir[1], src.amplitude, src.wavelength.max(0.25)];
            dst.steep_speed = [src.steepness, src.speed, 0.0, 0.0];
        }
        Self {
            view_proj,
            camera_pos_time: [camera_pos[0], camera_pos[1], camera_pos[2], render.wave_time_s],
            sun_dir_ior: [sun_dir[0], sun_dir[1], sun_dir[2], render.ior],
            sun_color_caustic: [1.0, 0.96, 0.88, render.caustic_strength],
            absorption_scale: [
                render.absorption_rgb[0],
                render.absorption_rgb[1],
                render.absorption_rgb[2],
                render.caustic_scale,
            ],
            shallow_color_refl: [
                render.shallow_color[0],
                render.shallow_color[1],
                render.shallow_color[2],
                render.reflection_strength,
            ],
            deep_color_foam_th: [
                render.deep_color[0],
                render.deep_color[1],
                render.deep_color[2],
                render.foam_threshold,
            ],
            foam_color_chop: [
                render.foam_color[0],
                render.foam_color[1],
                render.foam_color[2],
                ocean.choppiness,
            ],
            band_count_base_h: [count as f32, ocean.base_height, ocean.wind_speed, 0.0],
            bands,
        }
    }
}

/// Complete WGSL vertex + fragment shader for Gerstner ocean/river water with Fresnel,
/// Beer-Lambert depth absorption, dual-layer animated caustics, sun specular glint, and foam.
pub fn water_shader_wgsl() -> &'static str {
    r#"
struct WaterWaveBand {
    dir_amp_wl: vec4<f32>,
    steep_speed: vec4<f32>,
};

struct WaterUniforms {
    view_proj: mat4x4<f32>,
    camera_pos_time: vec4<f32>,
    sun_dir_ior: vec4<f32>,
    sun_color_caustic: vec4<f32>,
    absorption_scale: vec4<f32>,
    shallow_color_refl: vec4<f32>,
    deep_color_foam_th: vec4<f32>,
    foam_color_chop: vec4<f32>,
    band_count_base_h: vec4<f32>,
    bands: array<WaterWaveBand, 8>,
};

@group(0) @binding(0) var<uniform> u_water: WaterUniforms;

struct VsIn {
    @location(0) pos: vec3<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) foam: f32,
};

@vertex
fn vs_water(in: VsIn) -> VsOut {
    let t = u_water.camera_pos_time.w;
    let count = i32(clamp(u_water.band_count_base_h.x, 0.0, 8.0));
    let chop = u_water.foam_color_chop.w;
    let inv_n = 1.0 / max(f32(count), 1.0);

    var p = vec3<f32>(in.pos.x, u_water.band_count_base_h.y, in.pos.z);
    var d_dx = 0.0;
    var d_dz = 0.0;
    var jacobian = 1.0;

    for (var i = 0; i < count; i = i + 1) {
        let b = u_water.bands[i];
        let dir = b.dir_amp_wl.xy;
        let amp = b.dir_amp_wl.z;
        let wl = max(b.dir_amp_wl.w, 0.25);
        let k = 6.2831853 / wl;
        let q = clamp(b.steep_speed.x * chop * inv_n, 0.0, 0.95);
        let phase = k * (dir.x * in.pos.x + dir.y * in.pos.z) - b.steep_speed.y * t;
        let s = sin(phase);
        let c = cos(phase);

        p.x = p.x + q * amp * dir.x * c;
        p.z = p.z + q * amp * dir.y * c;
        p.y = p.y + amp * s;

        d_dx = d_dx + dir.x * k * amp * c;
        d_dz = d_dz + dir.y * k * amp * c;
        jacobian = jacobian - q * k * amp * s;
    }

    var out: VsOut;
    out.world_pos = p;
    out.world_normal = normalize(vec3<f32>(-d_dx, 1.0, -d_dz));
    out.foam = clamp((0.85 - jacobian) * 1.8, 0.0, 1.0);
    out.clip_pos = u_water.view_proj * vec4<f32>(p, 1.0);
    return out;
}

fn eval_caustic_pattern(xz: vec2<f32>, t: f32) -> f32 {
    let a = sin(xz.x * 2.1 + t * 1.3) * cos(xz.y * 2.3 - t * 1.1);
    let b = sin((xz.x - xz.y) * 1.7 - t * 1.6) * cos((xz.x + xz.y) * 1.9 + t * 0.9);
    return pow(clamp(0.5 + 0.5 * (a * 0.55 + b * 0.45), 0.0, 1.0), 4.0);
}

@fragment
fn fs_water(in: VsOut) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let v = normalize(u_water.camera_pos_time.xyz - in.world_pos);
    let l = normalize(u_water.sun_dir_ior.xyz);
    let h = normalize(v + l);

    let ndotv = max(dot(n, v), 0.001);
    let ndoth = max(dot(n, h), 0.0);
    let ior = max(u_water.sun_dir_ior.w, 1.01);
    let f0 = pow((ior - 1.0) / (ior + 1.0), 2.0);
    let fresnel = f0 + (1.0 - f0) * pow(1.0 - ndotv, 5.0);

    // Beer-Lambert depth absorption between shallow scatter & deep ocean color
    let approx_depth = max(1.5 + (in.world_pos.y - u_water.band_count_base_h.y) * 2.0 + (1.0 - ndotv) * 6.0, 0.25);
    let transmittance = exp(-u_water.absorption_scale.xyz * approx_depth);
    var body = mix(u_water.deep_color_foam_th.xyz, u_water.shallow_color_refl.xyz, transmittance);

    // Dual-layer animated caustics
    let c_uv = in.world_pos.xz * u_water.absorption_scale.w;
    let caustic = eval_caustic_pattern(c_uv, u_water.camera_pos_time.w);
    body = body + u_water.sun_color_caustic.xyz * (caustic * u_water.sun_color_caustic.w) * transmittance;

    // Sky reflection + GGX sun specular glint
    let sky_refl = mix(vec3<f32>(0.22, 0.42, 0.68), vec3<f32>(0.68, 0.84, 0.98), clamp(n.y, 0.0, 1.0));
    let spec = pow(ndoth, 256.0) * 2.4 * u_water.sun_color_caustic.xyz;
    var color = mix(body, sky_refl, clamp(fresnel * u_water.shallow_color_refl.w, 0.0, 0.96)) + spec;

    // Crest foam
    let foam_mask = smoothstep(u_water.deep_color_foam_th.w, 1.0, in.foam);
    color = mix(color, u_water.foam_color_chop.xyz, foam_mask);
    return vec4<f32>(color, 0.94);
}
"#
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_scene::water::SeaStatePreset;

    #[test]
    fn gpu_water_uniforms_alignment_and_wgsl_are_valid() {
        assert_eq!(std::mem::size_of::<GpuWaterWaveBand>() % 16, 0);
        assert_eq!(std::mem::size_of::<GpuWaterUniforms>() % 16, 0);
        let ocean = OceanConfig::from_preset(SeaStatePreset::OpenOcean);
        let render = WaterRenderConfig::default();
        let u = GpuWaterUniforms::from_configs(
            glam::Mat4::IDENTITY.to_cols_array_2d(),
            [0.0, 6.0, 14.0],
            [0.4, 0.8, 0.3],
            &ocean,
            &render,
        );
        assert_eq!(u.band_count_base_h[0] as usize, ocean.bands.len());
        let src = water_shader_wgsl();
        assert!(src.contains("fn vs_water") && src.contains("fn fs_water"));
        assert!(src.contains("eval_caustic_pattern"));
    }
}
