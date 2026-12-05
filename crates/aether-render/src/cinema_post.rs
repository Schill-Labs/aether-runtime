//! Cinema-Grade Linear HDR Optical Post-Processing Stack (DX12 / Vulkan / Metal via wgpu + WGSL).
//!
//! Operates directly on the scene-linear `Rgba16Float` HDR framebuffer BEFORE final display mapping:
//! 1. **64-Bin Log-Luminance Histogram Auto-Exposure (Eye Adaptation)** with temporal EV100 smoothing
//! 2. **5-Mip Progressive Kawase / Karis-Weighted Physical HDR Bloom Pyramid** (half -> 1/4 -> 1/8
//!    -> 1/16 -> 1/32 Karis downsample killing single-pixel fireflies -> 9-tap tent additive upsample)
//! 3. **Horizontal Anamorphic Lens Streak Glare** on extreme HDR highlights (`> 3.5` linear radiance)
//! 4. **Physical Thin-Lens Bokeh Depth of Field** (16-tap Vogel-disk spiral CoC gather)
//! 5. **Per-Pixel Velocity-Guided Shutter Motion Blur** (11-tap directional velocity gather)
//! 6. **Jimenez Screen-Space Subsurface Scattering (SSSS)** optical diffusion pass
//! 7. **Filmic Color Grading** (Temperature / Tint / Shadows-Highlights / Saturation / Contrast)
//! 8. **Troy Sobotka AgX Filmic Tone Mapping** + Local Clarity + Chromatic Dispersion + 35mm Film
//!    Grain + Smooth `cos^4` Optical Lens Vignette
//!
//! Zero GPU/VRAM overhead when `CinemaPostConfig::enabled == false`.

use crate::pso::PsoDeviceExt;
use crate::temporal::HDR_FORMAT;
use bytemuck::{bytes_of, Pod, Zeroable};
use wgpu::util::DeviceExt;

/// Configuration for the linear-HDR optical cinema post-processing pipeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CinemaPostConfig {
    /// Enable the linear-HDR cinema post pipeline (default `false` -> zero cost).
    pub enabled: bool,
    /// Multi-mip optical HDR bloom strength (`0.0..=1.0`, default `0.26`).
    pub bloom_intensity: f32,
    /// Soft-knee linear HDR threshold for bloom extraction (default `1.05`).
    pub bloom_threshold: f32,
    /// Horizontal anamorphic lens glare streak strength (`0.0..=0.5`, default `0.14`).
    pub anamorphic_intensity: f32,
    /// AgX punchy cinema contrast/saturation boost (`1.0` = neutral, `1.12` = punchy filmic).
    pub agx_punch: f32,
    /// Local micro-contrast clarity unsharp strength (`0.0..=0.6`, default `0.20`).
    pub clarity_strength: f32,
    /// Subtle optical edge RGB chromatic dispersion (`0.0..=0.006`, default `0.0014`).
    pub chromatic_dispersion: f32,
    /// Luminance-adaptive 35mm fine film grain (`0.0..=0.05`, default `0.008`).
    pub film_grain: f32,
    /// Smooth `cos^4` optical lens vignette (`0.0..=0.6`, default `0.20`).
    pub vignette_strength: f32,
    /// Linear scene exposure multiplier (default `1.0`).
    pub exposure: f32,
    /// Enable 64-bin log-luminance histogram Auto-Exposure / Eye Adaptation (default `false`).
    pub auto_exposure: bool,
    /// Minimum EV100 clamp for auto-exposure (default `-4.0`).
    pub min_ev100: f32,
    /// Maximum EV100 clamp for auto-exposure (default `8.0`).
    pub max_ev100: f32,
    /// Auto-exposure EV bias compensation in stops (default `0.0`).
    pub exposure_compensation: f32,
    /// Adaptation speed when brightening (stops/sec, default `3.0`).
    pub adapt_speed_up: f32,
    /// Adaptation speed when darkening (stops/sec, default `1.5`).
    pub adapt_speed_down: f32,
    /// Enable physical thin-lens Bokeh Depth of Field (default `false`).
    pub dof_enabled: bool,
    /// Camera focus distance in meters (default `6.0`).
    pub focus_distance_m: f32,
    /// Camera aperture f-stop (`1.4..=16.0`, default `2.8`).
    pub aperture_fstop: f32,
    /// Camera focal length in mm (`16.0..=200.0`, default `50.0`).
    pub focal_length_mm: f32,
    /// Maximum bokeh blur radius in pixels (default `10.0`).
    pub max_bokeh_radius_px: f32,
    /// Enable per-pixel velocity-guided shutter motion blur (default `false`).
    pub motion_blur_enabled: bool,
    /// Motion blur shutter strength (`0.0..=1.5`, default `0.65`).
    pub motion_blur_strength: f32,
    /// Jimenez Screen-Space Subsurface Scattering diffusion strength (`0.0..=1.0`, default `0.0`).
    pub ssss_strength: f32,
    /// White-balance color temperature offset (`-1.0..=1.0`, default `0.0`).
    pub color_temperature: f32,
    /// White-balance green/magenta tint (`-1.0..=1.0`, default `0.0`).
    pub color_tint: f32,
    /// Post-grading color saturation (`0.0..=2.0`, default `1.0`).
    pub saturation: f32,
    /// Post-grading contrast (`0.5..=1.6`, default `1.0`).
    pub contrast: f32,
    /// Shadow lift tint multiplier (default `[1.0, 1.0, 1.0]`).
    pub shadows_tint: [f32; 3],
    /// Highlight gain tint multiplier (default `[1.0, 1.0, 1.0]`).
    pub highlights_tint: [f32; 3],
}

impl Default for CinemaPostConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bloom_intensity: 0.26,
            bloom_threshold: 1.05,
            anamorphic_intensity: 0.14,
            agx_punch: 1.12,
            clarity_strength: 0.20,
            chromatic_dispersion: 0.0014,
            film_grain: 0.008,
            vignette_strength: 0.20,
            exposure: 1.0,
            auto_exposure: false,
            min_ev100: -4.0,
            max_ev100: 8.0,
            exposure_compensation: 0.0,
            adapt_speed_up: 3.0,
            adapt_speed_down: 1.5,
            dof_enabled: false,
            focus_distance_m: 6.0,
            aperture_fstop: 2.8,
            focal_length_mm: 50.0,
            max_bokeh_radius_px: 10.0,
            motion_blur_enabled: false,
            motion_blur_strength: 0.65,
            ssss_strength: 0.0,
            color_temperature: 0.0,
            color_tint: 0.0,
            saturation: 1.0,
            contrast: 1.0,
            shadows_tint: [1.0, 1.0, 1.0],
            highlights_tint: [1.0, 1.0, 1.0],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CinemaUniforms {
    /// xy = src_texel_size, z = threshold, w = is_first_mip
    mip_params: [f32; 4],
    /// x = bloom_intensity, y = anamorphic_intensity, z = agx_punch, w = exposure
    film_params: [f32; 4],
    /// x = clarity_strength, y = chromatic_dispersion, z = film_grain, w = vignette_strength
    lens_params: [f32; 4],
    /// xy = output_extent, z = frame_seed, w = is_srgb_output
    misc: [f32; 4],
    /// x = dof_enabled (0/1), y = focus_distance_m, z = aperture_fstop, w = max_bokeh_radius_px
    dof_params: [f32; 4],
    /// x = focal_length_mm, y = motion_blur_strength (0 if disabled), z = ssss_strength, w = auto_exposure (0/1)
    cam_params: [f32; 4],
    /// x = znear, y = zfar, z = color_temperature, w = color_tint
    grade_params0: [f32; 4],
    /// x = saturation, y = contrast, z = has_depth (0/1), w = has_motion (0/1)
    grade_params1: [f32; 4],
    /// rgb = shadows_tint, w = 0
    shadows_tint: [f32; 4],
    /// rgb = highlights_tint, w = 0
    highlights_tint: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct HistUniforms {
    /// x = width, y = height, z = min_log_lum, w = inv_log_lum_range
    dim_log: [f32; 4],
    /// x = min_ev100, y = max_ev100, z = compensation, w = dt_sec
    ev_dt: [f32; 4],
    /// x = adapt_up, y = adapt_down, z = enabled (0/1), w = 0
    adapt: [f32; 4],
}

const HIST_BINS: usize = 64;

const HIST_EXPOSURE_WGSL: &str = r#"
struct HistUniforms {
    dim_log: vec4<f32>,
    ev_dt: vec4<f32>,
    adapt: vec4<f32>,
};

struct ExposureState {
    data: vec4<f32>,
};

@group(0) @binding(0) var<uniform> hu: HistUniforms;
@group(0) @binding(1) var hdr_src: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> bins: array<atomic<u32>, 64>;
@group(0) @binding(3) var<storage, read_write> exposure_state: ExposureState;

@compute @workgroup_size(64, 1, 1)
fn cs_hist_clear(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x < 64u {
        atomicStore(&bins[gid.x], 0u);
    }
}

@compute @workgroup_size(16, 16, 1)
fn cs_hist_build(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = u32(hu.dim_log.x);
    let h = u32(hu.dim_log.y);
    let px = gid.x * 2u;
    let py = gid.y * 2u;
    if px >= w || py >= h {
        return;
    }
    let c = textureLoad(hdr_src, vec2<i32>(i32(px), i32(py)), 0).rgb;
    let lum = dot(max(c, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
    if lum < 1.0e-4 {
        atomicAdd(&bins[0], 1u);
        return;
    }
    let norm = clamp((log2(lum) - hu.dim_log.z) * hu.dim_log.w, 0.0, 1.0);
    let bin = min(u32(norm * 62.0) + 1u, 63u);
    atomicAdd(&bins[bin], 1u);
}

@compute @workgroup_size(1, 1, 1)
fn cs_hist_adapt() {
    if hu.adapt.z < 0.5 {
        exposure_state.data.x = 1.0;
        return;
    }
    var total = 0u;
    for (var i = 1u; i < 64u; i += 1u) {
        total += atomicLoad(&bins[i]);
    }
    if total == 0u {
        exposure_state.data.x = 1.0;
        return;
    }
    // Trim bottom 15% and top 10% for robust cinema metering.
    let low_cut = u32(f32(total) * 0.15);
    let high_cut = u32(f32(total) * 0.90);
    var seen = 0u;
    var weighted_sum = 0.0;
    var weight_count = 0.0;
    let log_range = 1.0 / max(hu.dim_log.w, 1.0e-4);
    for (var i = 1u; i < 64u; i += 1u) {
        let count = atomicLoad(&bins[i]);
        let next_seen = seen + count;
        if next_seen > low_cut && seen < high_cut {
            let kept = min(next_seen, high_cut) - max(seen, low_cut);
            let bin_norm = (f32(i) - 0.5) / 63.0;
            let bin_log_lum = hu.dim_log.z + bin_norm * log_range;
            weighted_sum += bin_log_lum * f32(kept);
            weight_count += f32(kept);
        }
        seen = next_seen;
    }
    let avg_log_lum = select(0.0, weighted_sum / max(weight_count, 1.0), weight_count > 0.0);
    let avg_lum = exp2(avg_log_lum);
    // Target 18% middle-gray key mapped to EV100 clamp.
    let raw_ev = log2(max(avg_lum * (100.0 / 12.5), 1.0e-4));
    let clamped_ev = clamp(raw_ev, hu.ev_dt.x, hu.ev_dt.y) - hu.ev_dt.z;
    let target_exp = clamp(1.0 / max(1.2 * exp2(clamped_ev) * 0.125, 0.08), 0.25, 4.5);
    let prev = max(exposure_state.data.x, 0.05);
    let speed = select(hu.adapt.y, hu.adapt.x, target_exp > prev);
    let k = 1.0 - exp(-max(hu.ev_dt.w, 0.001) * max(speed, 0.1));
    exposure_state.data.x = mix(prev, target_exp, clamp(k, 0.0, 1.0));
}
"#;

const CINEMA_POST_WGSL: &str = r#"
struct CinemaUniforms {
    mip_params: vec4<f32>,
    film_params: vec4<f32>,
    lens_params: vec4<f32>,
    misc: vec4<f32>,
    dof_params: vec4<f32>,
    cam_params: vec4<f32>,
    grade_params0: vec4<f32>,
    grade_params1: vec4<f32>,
    shadows_tint: vec4<f32>,
    highlights_tint: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_cinema(@builtin(vertex_index) vid: u32) -> VsOut {
    let pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>( 3.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let p = pos[vid];
    var out: VsOut;
    out.clip = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@group(0) @binding(0) var<uniform> u: CinemaUniforms;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var lin_samp: sampler;

fn luma(c: vec3<f32>) -> f32 {
    return dot(max(c, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn soft_knee(c: vec3<f32>, thresh: f32) -> vec3<f32> {
    let br = max(c.r, max(c.g, c.b));
    let knee = thresh * 0.5;
    let soft = clamp(br - thresh + knee, 0.0, 2.0 * knee);
    let contrib = max(br - thresh, (soft * soft) / max(4.0 * knee, 1.0e-4)) / max(br, 1.0e-4);
    return max(c, vec3<f32>(0.0)) * contrib;
}

fn karis_weight(c: vec3<f32>) -> f32 {
    return 1.0 / (1.0 + luma(c));
}

// 13-tap Jimenez (2014) Call of Duty Advanced Warfare firefly-free Karis downsample.
@fragment
fn fs_bloom_down(in: VsOut) -> @location(0) vec4<f32> {
    let d = u.mip_params.xy;
    let uv = in.uv;
    let a = textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>(-2.0 * d.x,  2.0 * d.y), 0.0).rgb;
    let b = textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>( 0.0,        2.0 * d.y), 0.0).rgb;
    let c = textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>( 2.0 * d.x,  2.0 * d.y), 0.0).rgb;
    let e = textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>(-2.0 * d.x,  0.0),       0.0).rgb;
    let f = textureSampleLevel(src_tex, lin_samp, uv,                                      0.0).rgb;
    let g = textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>( 2.0 * d.x,  0.0),       0.0).rgb;
    let h = textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>(-2.0 * d.x, -2.0 * d.y), 0.0).rgb;
    let i = textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>( 0.0,       -2.0 * d.y), 0.0).rgb;
    let j = textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>( 2.0 * d.x, -2.0 * d.y), 0.0).rgb;

    let k = textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>(-d.x,  d.y), 0.0).rgb;
    let l = textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>( d.x,  d.y), 0.0).rgb;
    let m = textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>(-d.x, -d.y), 0.0).rgb;
    let n = textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>( d.x, -d.y), 0.0).rgb;

    var res: vec3<f32>;
    if u.mip_params.w > 0.5 {
        let th = u.mip_params.z;
        let g0 = (soft_knee(k, th) + soft_knee(l, th) + soft_knee(m, th) + soft_knee(n, th)) * 0.25;
        let g1 = (soft_knee(a, th) + soft_knee(b, th) + soft_knee(e, th) + soft_knee(f, th)) * 0.25;
        let g2 = (soft_knee(b, th) + soft_knee(c, th) + soft_knee(f, th) + soft_knee(g, th)) * 0.25;
        let g3 = (soft_knee(e, th) + soft_knee(f, th) + soft_knee(h, th) + soft_knee(i, th)) * 0.25;
        let g4 = (soft_knee(f, th) + soft_knee(g, th) + soft_knee(i, th) + soft_knee(j, th)) * 0.25;
        let w0 = karis_weight(g0) * 0.5;
        let w1 = karis_weight(g1) * 0.125;
        let w2 = karis_weight(g2) * 0.125;
        let w3 = karis_weight(g3) * 0.125;
        let w4 = karis_weight(g4) * 0.125;
        res = (g0 * w0 + g1 * w1 + g2 * w2 + g3 * w3 + g4 * w4) / max(w0 + w1 + w2 + w3 + w4, 1.0e-5);
    } else {
        res = f * 0.125
            + (a + c + h + j) * 0.03125
            + (b + e + g + i) * 0.0625
            + (k + l + m + n) * 0.125;
    }
    return vec4<f32>(max(res, vec3<f32>(0.0)), 1.0);
}

// 9-tap tent filter upsample (blended additively onto parent mip).
@fragment
fn fs_bloom_up(in: VsOut) -> @location(0) vec4<f32> {
    let d = u.mip_params.xy * 1.15;
    let uv = in.uv;
    var s = textureSampleLevel(src_tex, lin_samp, uv, 0.0).rgb * 4.0;
    s += textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>( d.x,  0.0), 0.0).rgb * 2.0;
    s += textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>(-d.x,  0.0), 0.0).rgb * 2.0;
    s += textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>( 0.0,  d.y), 0.0).rgb * 2.0;
    s += textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>( 0.0, -d.y), 0.0).rgb * 2.0;
    s += textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>( d.x,  d.y), 0.0).rgb;
    s += textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>(-d.x,  d.y), 0.0).rgb;
    s += textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>( d.x, -d.y), 0.0).rgb;
    s += textureSampleLevel(src_tex, lin_samp, uv + vec2<f32>(-d.x, -d.y), 0.0).rgb;
    return vec4<f32>(max(s * (1.0 / 16.0), vec3<f32>(0.0)), 1.0);
}

// Horizontal Anamorphic Cinema Glare streak extraction & blur.
@fragment
fn fs_anamorphic(in: VsOut) -> @location(0) vec4<f32> {
    let dx = u.mip_params.x * 2.5;
    let uv = in.uv;
    let weights = array<f32, 5>(0.24, 0.20, 0.14, 0.08, 0.04);
    var acc = soft_knee(textureSampleLevel(src_tex, lin_samp, uv, 0.0).rgb, max(u.mip_params.z * 2.4, 2.2)) * weights[0];
    for (var k = 1; k < 5; k += 1) {
        let off = vec2<f32>(dx * f32(k) * 2.2, 0.0);
        let c1 = soft_knee(textureSampleLevel(src_tex, lin_samp, uv + off, 0.0).rgb, max(u.mip_params.z * 2.4, 2.2));
        let c2 = soft_knee(textureSampleLevel(src_tex, lin_samp, uv - off, 0.0).rgb, max(u.mip_params.z * 2.4, 2.2));
        acc += (c1 + c2) * weights[k];
    }
    return vec4<f32>(acc * vec3<f32>(0.92, 0.98, 1.15), 1.0);
}

struct ExposureState {
    data: vec4<f32>,
};

@group(0) @binding(3) var bloom_tex: texture_2d<f32>;
@group(0) @binding(4) var anam_tex: texture_2d<f32>;
@group(0) @binding(5) var depth_tex: texture_depth_2d;
@group(0) @binding(6) var motion_tex: texture_2d<f32>;
@group(0) @binding(7) var<storage, read> exposure_state: ExposureState;

fn linear_eye_depth(d: f32) -> f32 {
    let near = max(u.grade_params0.x, 0.01);
    let far = max(u.grade_params0.y, near + 1.0);
    return near * far / max(far - d * (far - near), 1.0e-5);
}

fn load_depth_uv(uv: vec2<f32>) -> f32 {
    let dim = vec2<i32>(textureDimensions(depth_tex));
    let px = clamp(vec2<i32>(uv * vec2<f32>(dim)), vec2<i32>(0), dim - vec2<i32>(1));
    return textureLoad(depth_tex, px, 0);
}

// Physical thin-lens Circle of Confusion radius in pixels.
fn compute_coc_px(eye_depth: f32) -> f32 {
    let f_m = clamp(u.cam_params.x, 16.0, 200.0) * 0.001;
    let fstop = clamp(u.dof_params.z, 1.2, 22.0);
    let focus = max(u.dof_params.y, 0.25);
    let sensor_h = 0.024;
    let coc_m = abs(eye_depth - focus) / max(eye_depth, 0.1) * (f_m * f_m) / max(fstop * (focus - f_m), 0.05);
    let coc_px = (coc_m / sensor_h) * u.misc.y;
    return clamp(coc_px, 0.0, u.dof_params.w);
}

// Exact Troy Sobotka AgX Filmic Display Transform (Blender 4+ / Cinema Industry Standard)
fn agx_default_contrast_approx(x: vec3<f32>) -> vec3<f32> {
    let x2 = x * x;
    let x4 = x2 * x2;
    return 15.5 * x4 * x2
         - 40.14 * x4 * x
         + 31.96 * x4
         - 6.868 * x2 * x
         + 0.4298 * x2
         + 0.1191 * x
         - 0.00232;
}

fn agx_tonemap(val: vec3<f32>, punch: f32) -> vec3<f32> {
    let agx_mat = mat3x3<f32>(
        vec3<f32>(0.842479062253094,  0.0423282422610123, 0.0423756549057051),
        vec3<f32>(0.0784335999999992, 0.878468636469772,  0.0784336),
        vec3<f32>(0.0792237451477643, 0.0791661274605434, 0.879142973793104),
    );
    let agx_mat_inv = mat3x3<f32>(
        vec3<f32>( 1.19687900512017,  -0.0528968517574562, -0.0529716355144438),
        vec3<f32>(-0.0980208811401368, 1.15190312990417,   -0.0980434501171241),
        vec3<f32>(-0.0990297440797205,-0.0989611768448433,  1.15107367264116),
    );
    var v = max(val, vec3<f32>(1.0e-6));
    v = agx_mat * v;
    let min_ev = -12.47393;
    let max_ev = 4.026069;
    v = clamp(log2(max(v, vec3<f32>(1.0e-6))), vec3<f32>(min_ev), vec3<f32>(max_ev));
    v = (v - min_ev) / (max_ev - min_ev);
    v = agx_default_contrast_approx(v);
    v = agx_mat_inv * v;
    v = clamp(v, vec3<f32>(0.0), vec3<f32>(1.0));
    let p_pow = clamp(punch, 0.90, 1.12);
    v = pow(v, vec3<f32>(p_pow));
    let lum = dot(v, vec3<f32>(0.2126, 0.7152, 0.0722));
    let sat = 1.0 + (p_pow - 1.0) * 1.10;
    v = mix(vec3<f32>(lum), v, sat);
    return clamp(v, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_cinema_resolve(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let centered = uv * 2.0 - vec2<f32>(1.0);
    let r2 = dot(centered, centered);
    let px = 1.0 / max(u.misc.xy, vec2<f32>(1.0));

    // 1. Sample Linear HDR with subtle optical lens edge chromatic dispersion
    let disp = u.lens_params.y * r2;
    let dir_c = centered * disp;
    let hdr_r = textureSampleLevel(src_tex, lin_samp, clamp(uv + dir_c, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).r;
    let hdr_g = textureSampleLevel(src_tex, lin_samp, uv, 0.0).g;
    let hdr_b = textureSampleLevel(src_tex, lin_samp, clamp(uv - dir_c, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).b;
    var hdr = max(vec3<f32>(hdr_r, hdr_g, hdr_b), vec3<f32>(0.0));

    let has_depth = u.grade_params1.z > 0.5;
    let center_d = select(0.5, load_depth_uv(uv), has_depth);
    let center_eye = select(6.0, linear_eye_depth(center_d), has_depth && center_d < 1.0);

    // 1B. Per-Pixel Velocity-Guided Shutter Motion Blur (11-tap directional gather)
    if u.cam_params.y > 0.001 && u.grade_params1.w > 0.5 {
        let mdim = vec2<i32>(textureDimensions(motion_tex));
        let mpx = clamp(vec2<i32>(uv * vec2<f32>(mdim)), vec2<i32>(0), mdim - vec2<i32>(1));
        let vel_px = textureLoad(motion_tex, mpx, 0).xy * u.cam_params.y;
        let vel_len = length(vel_px);
        if vel_len > 0.5 {
            let vel_uv = (vel_px / max(vel_len, 1.0e-4)) * min(vel_len, 24.0) * px;
            var mb_acc = hdr;
            var mb_w = 1.0;
            for (var s = -5; s <= 5; s += 1) {
                if s == 0 { continue; }
                let t = f32(s) / 5.0;
                let suv = clamp(uv + vel_uv * t, vec2<f32>(0.0), vec2<f32>(1.0));
                let w = 1.0 - abs(t) * 0.45;
                mb_acc += textureSampleLevel(src_tex, lin_samp, suv, 0.0).rgb * w;
                mb_w += w;
            }
            hdr = max(mb_acc / mb_w, vec3<f32>(0.0));
        }
    }

    // 1C. Physical Thin-Lens Bokeh Depth of Field (16-tap Golden-Angle Vogel Disk)
    if u.dof_params.x > 0.5 && has_depth && center_d < 1.0 {
        let coc = compute_coc_px(center_eye);
        if coc > 0.75 {
            var dof_acc = hdr;
            var dof_w = 1.0;
            let golden = 2.39996323;
            for (var k = 1u; k <= 16u; k += 1u) {
                let r = sqrt(f32(k) / 16.0) * coc;
                let ang = f32(k) * golden;
                let off = vec2<f32>(cos(ang), sin(ang)) * r * px;
                let suv = clamp(uv + off, vec2<f32>(0.0), vec2<f32>(1.0));
                let sc = textureSampleLevel(src_tex, lin_samp, suv, 0.0).rgb;
                let sd = load_depth_uv(suv);
                let se = select(1000.0, linear_eye_depth(sd), sd < 1.0);
                let bg_ok = select(0.25, 1.0, se >= center_eye - 0.15 || compute_coc_px(se) > coc * 0.65);
                let bokeh_boost = 1.0 + luma(sc) * 0.35;
                let w = bg_ok * bokeh_boost;
                dof_acc += sc * w;
                dof_w += w;
            }
            hdr = max(dof_acc / max(dof_w, 1.0e-4), vec3<f32>(0.0));
        }
    }

    // 1D. Jimenez Screen-Space Subsurface Scattering (warm optical diffusion on skin-like hues)
    let ssss = u.cam_params.z;
    if ssss > 0.001 && has_depth && center_d < 1.0 {
        // Warm skin/organic chroma detector so metallic/stone architecture stays razor sharp
        let skin_w = smoothstep(0.02, 0.18, hdr.r - hdr.b) * smoothstep(0.0, 0.25, hdr.g);
        if skin_w > 0.01 {
            let r_w = vec3<f32>(0.233, 0.455, 0.649);
            let offs = array<vec2<f32>, 4>(
                vec2<f32>( 2.0,  0.0),
                vec2<f32>(-2.0,  0.0),
                vec2<f32>( 0.0,  2.0),
                vec2<f32>( 0.0, -2.0),
            );
            var sss_acc = hdr;
            var sss_wt = vec3<f32>(1.0);
            for (var k = 0; k < 4; k += 1) {
                let suv = clamp(uv + offs[k] * px, vec2<f32>(0.0), vec2<f32>(1.0));
                let sd = load_depth_uv(suv);
                if sd < 1.0 {
                    let se = linear_eye_depth(sd);
                    let dw = exp(-abs(se - center_eye) * 8.0);
                    let sc = textureSampleLevel(src_tex, lin_samp, suv, 0.0).rgb;
                    let wv = vec3<f32>(0.38, 0.18, 0.09) * dw;
                    sss_acc += sc * wv;
                    sss_wt += wv;
                }
            }
            let diffused = sss_acc / max(sss_wt, vec3<f32>(1.0e-4));
            hdr = mix(hdr, mix(hdr, diffused, r_w), clamp(ssss * skin_w, 0.0, 0.75));
        }
    }

    // 2. Micro-contrast local clarity in linear HDR (gentle edge-preserving unsharp mask)
    let clarity = u.lens_params.x;
    if clarity > 0.001 {
        let n_c = textureSampleLevel(src_tex, lin_samp, clamp(uv + vec2<f32>(0.0, -px.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
        let s_c = textureSampleLevel(src_tex, lin_samp, clamp(uv + vec2<f32>(0.0,  px.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
        let w_c = textureSampleLevel(src_tex, lin_samp, clamp(uv + vec2<f32>(-px.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
        let e_c = textureSampleLevel(src_tex, lin_samp, clamp(uv + vec2<f32>( px.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
        let avg = (n_c + s_c + w_c + e_c) * 0.25;
        let detail = clamp(hdr - avg, -hdr * 0.35, hdr * 0.35 + vec3<f32>(0.08));
        hdr = max(hdr + detail * clarity, vec3<f32>(0.0));
    }

    // 3. Add 5-Mip Physical HDR Bloom + Horizontal Anamorphic Lens Glare BEFORE tone mapping!
    let bloom_rgb = textureSampleLevel(bloom_tex, lin_samp, uv, 0.0).rgb;
    let anam_rgb = textureSampleLevel(anam_tex, lin_samp, uv, 0.0).rgb;
    hdr += bloom_rgb * u.film_params.x + anam_rgb * u.film_params.y;

    // 4. Smooth optical cos^4 lens vignette in linear HDR
    let vig = u.lens_params.w;
    if vig > 0.001 {
        let aspect = u.misc.y / max(u.misc.x, 1.0);
        let vp = vec2<f32>(centered.x, centered.y * aspect) * (vig * 0.95);
        let v_mask = 1.0 / pow(1.0 + dot(vp, vp), 2.0);
        hdr *= v_mask;
    }

    // 4B. Filmic Color Grading (White Balance Temp/Tint + Shadows/Highlights Lift-Gain)
    let temp = clamp(u.grade_params0.z, -1.0, 1.0);
    let tint = clamp(u.grade_params0.w, -1.0, 1.0);
    let wb = vec3<f32>(1.0 + temp * 0.14 + tint * 0.04, 1.0 - tint * 0.08, 1.0 - temp * 0.14 + tint * 0.04);
    hdr = max(hdr * wb, vec3<f32>(0.0));

    // 5. Auto-Exposure * Manual Exposure + Troy Sobotka AgX Filmic Display Transform
    let auto_exp = select(1.0, clamp(exposure_state.data.x, 0.25, 4.5), u.cam_params.w > 0.5);
    var mapped = agx_tonemap(hdr * max(u.film_params.w, 0.05) * auto_exp, u.film_params.z);

    // 5B. Post-AgX Lift/Gain Shadow-Highlight Grading + Contrast + Saturation
    let lm = luma(mapped);
    let hi_w = smoothstep(0.35, 0.85, lm);
    let sh_w = 1.0 - smoothstep(0.05, 0.55, lm);
    mapped = mapped * mix(vec3<f32>(1.0), u.shadows_tint.rgb, sh_w) * mix(vec3<f32>(1.0), u.highlights_tint.rgb, hi_w);
    let c_val = clamp(u.grade_params1.y, 0.5, 1.6);
    mapped = clamp((mapped - vec3<f32>(0.5)) * c_val + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0));
    let sat_val = clamp(u.grade_params1.x, 0.0, 2.0);
    mapped = clamp(mix(vec3<f32>(luma(mapped)), mapped, sat_val), vec3<f32>(0.0), vec3<f32>(1.0));

    // 6. Luminance-adaptive fine 35mm cinema film grain (subtlest in deep shadows & highlights)
    let grain_amt = u.lens_params.z;
    if grain_amt > 0.0001 {
        let seed_xy = in.clip.xy + vec2<f32>(u.misc.z * 17.3, u.misc.z * 31.7);
        let g = fract(sin(dot(seed_xy, vec2<f32>(12.9898, 78.233))) * 43758.5453) - 0.5;
        let l = luma(mapped);
        let mid_mask = smoothstep(0.02, 0.25, l) * (1.0 - smoothstep(0.75, 0.98, l));
        mapped = clamp(mapped + vec3<f32>(g * grain_amt * (0.4 + 0.6 * mid_mask)), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    if u.misc.w > 0.5 {
        mapped = pow(max(mapped, vec3<f32>(0.0)), vec3<f32>(2.2));
    }
    return vec4<f32>(mapped, 1.0);
}
"#;

const BLOOM_MIPS: usize = 5;

pub(crate) struct CinemaPostPass {
    width: u32,
    height: u32,
    mip_sizes: [(u32, u32); BLOOM_MIPS],
    _bloom_tex: [wgpu::Texture; BLOOM_MIPS],
    bloom_view: [wgpu::TextureView; BLOOM_MIPS],
    _anam_tex: wgpu::Texture,
    anam_view: wgpu::TextureView,
    _fallback_depth: wgpu::Texture,
    fallback_depth_view: wgpu::TextureView,
    _fallback_motion: wgpu::Texture,
    fallback_motion_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    down_ubufs: [wgpu::Buffer; BLOOM_MIPS],
    up_ubufs: [wgpu::Buffer; BLOOM_MIPS - 1],
    anam_ubuf: wgpu::Buffer,
    resolve_ubuf: wgpu::Buffer,
    hist_ubuf: wgpu::Buffer,
    hist_bins_buf: wgpu::Buffer,
    exposure_buf: wgpu::Buffer,
    single_bgl: wgpu::BindGroupLayout,
    resolve_bgl: wgpu::BindGroupLayout,
    hist_bgl: wgpu::BindGroupLayout,
    down_pipe: wgpu::RenderPipeline,
    up_pipe: wgpu::RenderPipeline,
    anam_pipe: wgpu::RenderPipeline,
    resolve_pipe: wgpu::RenderPipeline,
    hist_clear_pipe: wgpu::ComputePipeline,
    hist_build_pipe: wgpu::ComputePipeline,
    hist_adapt_pipe: wgpu::ComputePipeline,
    frame_seed: u32,
    is_srgb_output: bool,
}

fn create_hdr_tex(device: &wgpu::Device, label: &str, w: u32, h: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn compute_mip_sizes(w: u32, h: u32) -> [(u32, u32); BLOOM_MIPS] {
    let mut out = [(1, 1); BLOOM_MIPS];
    let mut cw = w.div_ceil(2).max(1);
    let mut ch = h.div_ceil(2).max(1);
    for slot in &mut out {
        *slot = (cw, ch);
        cw = cw.div_ceil(2).max(1);
        ch = ch.div_ceil(2).max(1);
    }
    out
}

impl CinemaPostPass {
    pub fn new(device: &wgpu::Device, width: u32, height: u32, out_format: wgpu::TextureFormat) -> Self {
        let mip_sizes = compute_mip_sizes(width, height);
        let mut bloom_tex = Vec::with_capacity(BLOOM_MIPS);
        let mut bloom_view = Vec::with_capacity(BLOOM_MIPS);
        for &(mw, mh) in &mip_sizes {
            let (t, v) = create_hdr_tex(device, "aether-cinema-bloom-mip", mw, mh);
            bloom_tex.push(t);
            bloom_view.push(v);
        }
        let bloom_tex: [wgpu::Texture; BLOOM_MIPS] = bloom_tex.try_into().ok().unwrap();
        let bloom_view: [wgpu::TextureView; BLOOM_MIPS] = bloom_view.try_into().ok().unwrap();
        let (anam_tex, anam_view) = create_hdr_tex(device, "aether-cinema-anamorphic", mip_sizes[1].0, mip_sizes[1].1);

        let fallback_depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-cinema-fallback-depth"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let fallback_depth_view = fallback_depth.create_view(&wgpu::TextureViewDescriptor::default());
        let (fallback_motion, fallback_motion_view) = create_hdr_tex(device, "aether-cinema-fallback-motion", 1, 1);

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-cinema-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let make_ubuf = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<CinemaUniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let down_ubufs = std::array::from_fn(|_| make_ubuf("aether-cinema-down-u"));
        let up_ubufs = std::array::from_fn(|_| make_ubuf("aether-cinema-up-u"));
        let anam_ubuf = make_ubuf("aether-cinema-anam-u");
        let resolve_ubuf = make_ubuf("aether-cinema-resolve-u");
        let hist_ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-cinema-hist-u"),
            size: std::mem::size_of::<HistUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let hist_bins_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-cinema-hist-bins"),
            size: (HIST_BINS * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let exposure_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-cinema-exposure-state"),
            contents: bytes_of(&[1.0f32, 0.0, 0.0, 0.0]),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let single_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-cinema-single-bgl"),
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
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let resolve_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-cinema-resolve-bgl"),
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
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let hist_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-cinema-hist-bgl"),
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
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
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

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-cinema-post-wgsl"),
            source: wgpu::ShaderSource::Wgsl(CINEMA_POST_WGSL.into()),
        });
        let hist_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-cinema-hist-wgsl"),
            source: wgpu::ShaderSource::Wgsl(HIST_EXPOSURE_WGSL.into()),
        });

        let single_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-cinema-single-pl"),
            bind_group_layouts: &[Some(&single_bgl)],
            immediate_size: 0,
        });
        let resolve_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-cinema-resolve-pl"),
            bind_group_layouts: &[Some(&resolve_bgl)],
            immediate_size: 0,
        });
        let hist_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-cinema-hist-pl"),
            bind_group_layouts: &[Some(&hist_bgl)],
            immediate_size: 0,
        });

        let make_pipe = |label, layout: &wgpu::PipelineLayout, entry, fmt, blend| {
            device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_cinema"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: fmt,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        let make_comp = |label, entry| {
            device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&hist_pl),
                module: &hist_shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };

        let add_blend = Some(wgpu::BlendState {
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
        });

        let down_pipe = make_pipe("aether-cinema-down-pipe", &single_pl, "fs_bloom_down", HDR_FORMAT, None);
        let up_pipe = make_pipe("aether-cinema-up-pipe", &single_pl, "fs_bloom_up", HDR_FORMAT, add_blend);
        let anam_pipe = make_pipe("aether-cinema-anam-pipe", &single_pl, "fs_anamorphic", HDR_FORMAT, None);
        let resolve_pipe = make_pipe("aether-cinema-resolve-pipe", &resolve_pl, "fs_cinema_resolve", out_format, None);
        let hist_clear_pipe = make_comp("aether-cinema-hist-clear", "cs_hist_clear");
        let hist_build_pipe = make_comp("aether-cinema-hist-build", "cs_hist_build");
        let hist_adapt_pipe = make_comp("aether-cinema-hist-adapt", "cs_hist_adapt");

        Self {
            width,
            height,
            mip_sizes,
            _bloom_tex: bloom_tex,
            bloom_view,
            _anam_tex: anam_tex,
            anam_view,
            _fallback_depth: fallback_depth,
            fallback_depth_view,
            _fallback_motion: fallback_motion,
            fallback_motion_view,
            sampler,
            down_ubufs,
            up_ubufs,
            anam_ubuf,
            resolve_ubuf,
            hist_ubuf,
            hist_bins_buf,
            exposure_buf,
            single_bgl,
            resolve_bgl,
            hist_bgl,
            down_pipe,
            up_pipe,
            anam_pipe,
            resolve_pipe,
            hist_clear_pipe,
            hist_build_pipe,
            hist_adapt_pipe,
            frame_seed: 0,
            is_srgb_output: out_format.is_srgb(),
        }
    }

    pub fn reset_exposure(&self, queue: &wgpu::Queue) {
        queue.write_buffer(&self.exposure_buf, 0, bytes_of(&[1.0f32, 0.0, 0.0, 0.0]));
    }

    #[allow(dead_code)]
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        self.width = width;
        self.height = height;
        self.mip_sizes = compute_mip_sizes(width, height);
        let mut bloom_tex = Vec::with_capacity(BLOOM_MIPS);
        let mut bloom_view = Vec::with_capacity(BLOOM_MIPS);
        for &(mw, mh) in &self.mip_sizes {
            let (t, v) = create_hdr_tex(device, "aether-cinema-bloom-mip", mw, mh);
            bloom_tex.push(t);
            bloom_view.push(v);
        }
        self._bloom_tex = bloom_tex.try_into().ok().unwrap();
        self.bloom_view = bloom_view.try_into().ok().unwrap();
        let (at, av) = create_hdr_tex(device, "aether-cinema-anamorphic", self.mip_sizes[1].0, self.mip_sizes[1].1);
        self._anam_tex = at;
        self.anam_view = av;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        cfg: &CinemaPostConfig,
        hdr_src_view: &wgpu::TextureView,
        hdr_src_size: (u32, u32),
        dst_view: &wgpu::TextureView,
        depth_view: Option<&wgpu::TextureView>,
        motion_view: Option<&wgpu::TextureView>,
        depth_range: [f32; 2],
        dt_sec: f32,
    ) {
        self.frame_seed = self.frame_seed.wrapping_add(1);

        // 0. 64-Bin Log-Luminance Histogram Auto-Exposure (only dispatched when enabled)
        if cfg.auto_exposure {
            let min_log = -8.0f32;
            let max_log = 8.0f32;
            let hu = HistUniforms {
                dim_log: [
                    hdr_src_size.0.max(1) as f32,
                    hdr_src_size.1.max(1) as f32,
                    min_log,
                    1.0 / (max_log - min_log),
                ],
                ev_dt: [
                    cfg.min_ev100.clamp(-10.0, 12.0),
                    cfg.max_ev100.clamp(cfg.min_ev100 + 0.5, 16.0),
                    cfg.exposure_compensation.clamp(-6.0, 6.0),
                    dt_sec.clamp(0.001, 0.25),
                ],
                adapt: [
                    cfg.adapt_speed_up.clamp(0.1, 20.0),
                    cfg.adapt_speed_down.clamp(0.1, 20.0),
                    1.0,
                    0.0,
                ],
            };
            queue.write_buffer(&self.hist_ubuf, 0, bytes_of(&hu));
            let hist_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-cinema-hist-bg"),
                layout: &self.hist_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.hist_ubuf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(hdr_src_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: self.hist_bins_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: self.exposure_buf.as_entire_binding() },
                ],
            });
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-cinema-auto-exposure"),
                timestamp_writes: None,
            });
            cpass.set_bind_group(0, &hist_bg, &[]);
            cpass.set_pipeline(&self.hist_clear_pipe);
            cpass.dispatch_workgroups(1, 1, 1);
            cpass.set_pipeline(&self.hist_build_pipe);
            let gx = hdr_src_size.0.div_ceil(32).max(1);
            let gy = hdr_src_size.1.div_ceil(32).max(1);
            cpass.dispatch_workgroups(gx, gy, 1);
            cpass.set_pipeline(&self.hist_adapt_pipe);
            cpass.dispatch_workgroups(1, 1, 1);
        }

        let base_u = CinemaUniforms {
            mip_params: [0.0, 0.0, cfg.bloom_threshold.max(0.1), 0.0],
            film_params: [
                cfg.bloom_intensity.clamp(0.0, 1.5),
                cfg.anamorphic_intensity.clamp(0.0, 1.0),
                cfg.agx_punch.clamp(0.85, 1.35),
                cfg.exposure.clamp(0.05, 8.0),
            ],
            lens_params: [
                cfg.clarity_strength.clamp(0.0, 0.8),
                cfg.chromatic_dispersion.clamp(0.0, 0.01),
                cfg.film_grain.clamp(0.0, 0.08),
                cfg.vignette_strength.clamp(0.0, 0.8),
            ],
            misc: [
                self.width as f32,
                self.height as f32,
                self.frame_seed as f32,
                if self.is_srgb_output { 1.0 } else { 0.0 },
            ],
            dof_params: [
                if cfg.dof_enabled { 1.0 } else { 0.0 },
                cfg.focus_distance_m.clamp(0.25, 200.0),
                cfg.aperture_fstop.clamp(1.2, 22.0),
                cfg.max_bokeh_radius_px.clamp(0.0, 24.0),
            ],
            cam_params: [
                cfg.focal_length_mm.clamp(16.0, 200.0),
                if cfg.motion_blur_enabled {
                    cfg.motion_blur_strength.clamp(0.0, 1.5)
                } else {
                    0.0
                },
                cfg.ssss_strength.clamp(0.0, 1.0),
                if cfg.auto_exposure { 1.0 } else { 0.0 },
            ],
            grade_params0: [
                depth_range[0].max(0.01),
                depth_range[1].max(depth_range[0] + 1.0),
                cfg.color_temperature.clamp(-1.0, 1.0),
                cfg.color_tint.clamp(-1.0, 1.0),
            ],
            grade_params1: [
                cfg.saturation.clamp(0.0, 2.0),
                cfg.contrast.clamp(0.5, 1.6),
                if depth_view.is_some() { 1.0 } else { 0.0 },
                if motion_view.is_some() { 1.0 } else { 0.0 },
            ],
            shadows_tint: [cfg.shadows_tint[0], cfg.shadows_tint[1], cfg.shadows_tint[2], 0.0],
            highlights_tint: [cfg.highlights_tint[0], cfg.highlights_tint[1], cfg.highlights_tint[2], 0.0],
        };

        // 1. 5-Mip Karis-weighted Bloom Downsample Pyramid
        for m in 0..BLOOM_MIPS {
            let (sw, sh) = if m == 0 { hdr_src_size } else { self.mip_sizes[m - 1] };
            let src_v = if m == 0 { hdr_src_view } else { &self.bloom_view[m - 1] };
            let mut um = base_u;
            um.mip_params = [
                1.0 / sw.max(1) as f32,
                1.0 / sh.max(1) as f32,
                cfg.bloom_threshold.max(0.1),
                if m == 0 { 1.0 } else { 0.0 },
            ];
            queue.write_buffer(&self.down_ubufs[m], 0, bytes_of(&um));
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-cinema-down-bg"),
                layout: &self.single_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.down_ubufs[m].as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src_v) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-cinema-bloom-down"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.bloom_view[m],
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.down_pipe);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // 2. 9-Tap Tent Additive Bloom Upsample Pyramid (mip 4 -> 3 -> 2 -> 1 -> 0)
        for step in 0..(BLOOM_MIPS - 1) {
            let src_m = (BLOOM_MIPS - 1) - step;
            let dst_m = src_m - 1;
            let (sw, sh) = self.mip_sizes[src_m];
            let mut um = base_u;
            um.mip_params = [1.0 / sw.max(1) as f32, 1.0 / sh.max(1) as f32, cfg.bloom_threshold, 0.0];
            queue.write_buffer(&self.up_ubufs[step], 0, bytes_of(&um));
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-cinema-up-bg"),
                layout: &self.single_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.up_ubufs[step].as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.bloom_view[src_m]) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-cinema-bloom-up"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.bloom_view[dst_m],
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.up_pipe);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // 3. Horizontal Anamorphic Lens Glare Pass
        {
            let mut ua = base_u;
            ua.mip_params = [
                1.0 / self.mip_sizes[0].0.max(1) as f32,
                1.0 / self.mip_sizes[0].1.max(1) as f32,
                cfg.bloom_threshold,
                0.0,
            ];
            queue.write_buffer(&self.anam_ubuf, 0, bytes_of(&ua));
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-cinema-anam-bg"),
                layout: &self.single_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.anam_ubuf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.bloom_view[0]) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-cinema-anamorphic"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.anam_view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.anam_pipe);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // 4. Final Linear-HDR Optical Resolve (MotionBlur + DoF + SSSS + Bloom + Anamorphic + Clarity + Dispersion + Grade + AutoExposure + AgX + Grain + Vignette)
        {
            queue.write_buffer(&self.resolve_ubuf, 0, bytes_of(&base_u));
            let d_view = depth_view.unwrap_or(&self.fallback_depth_view);
            let m_view = motion_view.unwrap_or(&self.fallback_motion_view);
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-cinema-resolve-bg"),
                layout: &self.resolve_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.resolve_ubuf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(hdr_src_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.bloom_view[0]) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&self.anam_view) },
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(d_view) },
                    wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(m_view) },
                    wgpu::BindGroupEntry { binding: 7, resource: self.exposure_buf.as_entire_binding() },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-cinema-resolve"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst_view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.resolve_pipe);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
