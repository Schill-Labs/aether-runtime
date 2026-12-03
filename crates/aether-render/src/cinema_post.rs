//! Cinema-Grade Linear HDR Optical Post-Processing Stack (DX12 / Vulkan / Metal via wgpu + WGSL).
//!
//! Operates directly on the scene-linear `Rgba16Float` HDR framebuffer BEFORE final display mapping:
//! 1. **5-Mip Progressive Kawase / Karis-Weighted Physical HDR Bloom Pyramid** (half -> 1/4 -> 1/8
//!    -> 1/16 -> 1/32 Karis downsample killing single-pixel fireflies -> 9-tap tent additive upsample)
//! 2. **Horizontal Anamorphic Lens Streak Glare** on extreme HDR highlights (`> 3.5` linear radiance)
//! 3. **Troy Sobotka AgX Filmic Tone Mapping** (exact AgX inset matrix -> 6th-order sigmoid curve ->
//!    outset matrix + Punchy cinema saturation & contrast look preserving natural skin tones)
//! 4. **Micro-Contrast Local Clarity + Subtle Edge Chromatic Dispersion + Luminance-Adaptive 35mm
//!    Film Grain + Smooth `cos^4` Optical Lens Vignette**
//!
//! Zero GPU/VRAM overhead when `CinemaPostConfig::enabled == false`.

use crate::temporal::HDR_FORMAT;
use bytemuck::{bytes_of, Pod, Zeroable};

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
    /// xy = output_extent, z = frame_seed, w = reserved
    misc: [f32; 4],
}

const CINEMA_POST_WGSL: &str = r#"
struct CinemaUniforms {
    mip_params: vec4<f32>,
    film_params: vec4<f32>,
    lens_params: vec4<f32>,
    misc: vec4<f32>,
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
    // Classic cinema cool-amber optical coating tint on horizontal streak
    return vec4<f32>(acc * vec3<f32>(0.92, 0.98, 1.15), 1.0);
}

@group(0) @binding(3) var bloom_tex: texture_2d<f32>;
@group(0) @binding(4) var anam_tex: texture_2d<f32>;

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
    // Subtle cinema look (preserve dark fabric & facial shadow detail while keeping crisp filmic contrast)
    let p_pow = clamp(punch, 0.90, 1.12);
    v = pow(v, vec3<f32>(p_pow));
    let lum = dot(v, vec3<f32>(0.2126, 0.7152, 0.0722));
    let sat = 1.0 + (p_pow - 1.0) * 1.10;
    v = mix(vec3<f32>(lum), v, sat);
    // AgX outputs sRGB-encoded display values; convert back to linear for Rgba8UnormSrgb or keep direct for Rgba8Unorm.
    // Note: Renderer display texture is Rgba8Unorm (display-encoded), matching taa.wgsl ACES output!
    return clamp(v, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_cinema_resolve(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let centered = uv * 2.0 - vec2<f32>(1.0);
    let r2 = dot(centered, centered);

    // 1. Sample Linear HDR with subtle optical lens edge chromatic dispersion
    let disp = u.lens_params.y * r2;
    let dir_c = centered * disp;
    let hdr_r = textureSampleLevel(src_tex, lin_samp, clamp(uv + dir_c, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).r;
    let hdr_g = textureSampleLevel(src_tex, lin_samp, uv, 0.0).g;
    let hdr_b = textureSampleLevel(src_tex, lin_samp, clamp(uv - dir_c, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).b;
    var hdr = max(vec3<f32>(hdr_r, hdr_g, hdr_b), vec3<f32>(0.0));

    // 2. Micro-contrast local clarity in linear HDR (gentle edge-preserving unsharp mask)
    let clarity = u.lens_params.x;
    if clarity > 0.001 {
        let px = 1.0 / max(u.misc.xy, vec2<f32>(1.0));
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

    // 5. Exposure + Troy Sobotka AgX Filmic Display Transform
    var mapped = agx_tonemap(hdr * max(u.film_params.w, 0.05), u.film_params.z);

    // 6. Luminance-adaptive fine 35mm cinema film grain (subtlest in deep shadows & highlights)
    let grain_amt = u.lens_params.z;
    if grain_amt > 0.0001 {
        let seed_xy = in.clip.xy + vec2<f32>(u.misc.z * 17.3, u.misc.z * 31.7);
        let g = fract(sin(dot(seed_xy, vec2<f32>(12.9898, 78.233))) * 43758.5453) - 0.5;
        let l = luma(mapped);
        let mid_mask = smoothstep(0.02, 0.25, l) * (1.0 - smoothstep(0.75, 0.98, l));
        mapped = clamp(mapped + vec3<f32>(g * grain_amt * (0.4 + 0.6 * mid_mask)), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    // If the render target is hardware sRGB (*UnormSrgb), convert AgX display-sRGB back to linear
    // so the ROP hardware sRGB encode produces exact AgX display output without double-gamma!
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
    sampler: wgpu::Sampler,
    // Separate uniform buffer per step so all passes can be recorded in a single CommandEncoder!
    down_ubufs: [wgpu::Buffer; BLOOM_MIPS],
    up_ubufs: [wgpu::Buffer; BLOOM_MIPS - 1],
    anam_ubuf: wgpu::Buffer,
    resolve_ubuf: wgpu::Buffer,
    single_bgl: wgpu::BindGroupLayout,
    resolve_bgl: wgpu::BindGroupLayout,
    down_pipe: wgpu::RenderPipeline,
    up_pipe: wgpu::RenderPipeline,
    anam_pipe: wgpu::RenderPipeline,
    resolve_pipe: wgpu::RenderPipeline,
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
            ],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-cinema-post-wgsl"),
            source: wgpu::ShaderSource::Wgsl(CINEMA_POST_WGSL.into()),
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

        let make_pipe = |label, layout: &wgpu::PipelineLayout, entry, fmt, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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

        Self {
            width,
            height,
            mip_sizes,
            _bloom_tex: bloom_tex,
            bloom_view,
            _anam_tex: anam_tex,
            anam_view,
            sampler,
            down_ubufs,
            up_ubufs,
            anam_ubuf,
            resolve_ubuf,
            single_bgl,
            resolve_bgl,
            down_pipe,
            up_pipe,
            anam_pipe,
            resolve_pipe,
            frame_seed: 0,
            is_srgb_output: out_format.is_srgb(),
        }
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
    ) {
        self.frame_seed = self.frame_seed.wrapping_add(1);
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

        // 4. Final Linear-HDR Optical Resolve (Bloom + Anamorphic + Clarity + Dispersion + AgX + Grain + Vignette)
        {
            queue.write_buffer(&self.resolve_ubuf, 0, bytes_of(&base_u));
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-cinema-resolve-bg"),
                layout: &self.resolve_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.resolve_ubuf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(hdr_src_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.bloom_view[0]) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&self.anam_view) },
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
