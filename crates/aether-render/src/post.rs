//! MirrorDepth SSR + BounceField lean GI + ContactShade (fullscreen composite).
//!
//! Agent-first inventions — **not** Lumen / Nanite / hardware RT / hw AO.
//! Raytracing scorecard axis is AE-34 (complementary PR).

use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct PostUniformsV2 {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
    /// xy = resolution, z = ssr_enabled, w = bounce_enabled
    pub params: [f32; 4],
    /// x = ssr_max_steps, y = ssr_stride_px, z = bounce_radius_px, w = bounce_strength
    pub tune: [f32; 4],
    /// x = rcas_sharpness (0.0..=1.0), yzw = reserved
    pub rcas: [f32; 4],
    /// x = fog_density, y = fog_height_falloff, z = bloom_intensity, w = godray_strength
    pub atmosphere: [f32; 4],
    /// rgb = fog_color, w = sun_anisotropy (0.0..0.95)
    pub fog_color: [f32; 4],
    /// xyz = normalized sun direction, w = sun intensity
    pub sun_dir: [f32; 4],
}

pub const POST_WGSL_V2: &str = r#"
struct PostUniforms {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    params: vec4<f32>,
    tune: vec4<f32>,
    rcas: vec4<f32>,
    atmosphere: vec4<f32>,
    fog_color: vec4<f32>,
    sun_dir: vec4<f32>,
};

@group(0) @binding(0) var<uniform> post: PostUniforms;
@group(0) @binding(1) var scene_color: texture_2d<f32>;
@group(0) @binding(2) var scene_aux: texture_2d<f32>;
@group(0) @binding(3) var scene_depth: texture_depth_2d;
@group(0) @binding(4) var samp: sampler;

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

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(post.params.xy);
    let depth_dims = vec2<f32>(textureDimensions(scene_depth));
    let uv = in.uv;
    let base = textureSampleLevel(scene_color, samp, uv, 0.0);
    let aux = textureSampleLevel(scene_aux, samp, uv, 0.0);
    let depth = textureLoad(scene_depth, vec2<i32>(clamp(uv * depth_dims, vec2<f32>(0.0), depth_dims - 1.0)), 0);

    if (depth >= 0.9999) {
        if (post.atmosphere.x > 0.0001 && post.sun_dir.w > 0.0) {
            let sky_world = world_from_uv_depth(uv, 0.999);
            let sky_dir = normalize(sky_world - post.camera_pos.xyz);
            let sun_d = normalize(post.sun_dir.xyz);
            let elev = clamp(sky_dir.y, 0.0, 1.0);
            let rayleigh = mix(vec3<f32>(0.58, 0.72, 0.92), vec3<f32>(0.14, 0.34, 0.76), pow(elev, 0.55));
            let cos_s = max(dot(sky_dir, sun_d), 0.0);
            let mie = vec3<f32>(1.0, 0.86, 0.62) * (pow(cos_s, 12.0) * 0.45 + pow(cos_s, 180.0) * 1.8);
            let sky_hdr = rayleigh * 1.15 + mie;
            let sky_aces = clamp((sky_hdr * (2.51 * sky_hdr + 0.03)) / (sky_hdr * (2.43 * sky_hdr + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
            return vec4<f32>(sky_aces, 1.0);
        }
        return base;
    }

    let n = normalize(aux.xyz * 2.0 - 1.0);
    let roughness = max(aux.w, 0.04);
    let world = world_from_uv_depth(uv, depth);
    let v = normalize(post.camera_pos.xyz - world);
    let r = reflect(-v, n);

    var color = base.rgb;
    let ssr_on = post.params.z > 0.5;
    let bounce_on = post.params.w > 0.5;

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

    // Fast 4-tap checkerboard world-space concave micro-contact AO (half bandwidth at 4K,
    // zero darkening on flat planes, full 8-direction coverage under TAA).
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

    // Volumetric exponential height fog + Henyey-Greenstein sun forward scattering (god-rays).
    let fog_density = post.atmosphere.x;
    if (fog_density > 0.0001) {
        let to_world = world - post.camera_pos.xyz;
        let dist = length(to_world);
        let ray_dir = to_world / max(dist, 1.0e-4);
        let height_falloff = max(post.atmosphere.y, 0.01);
        let avg_h = 0.5 * (post.camera_pos.y + world.y);
        let height_factor = exp(-max(avg_h, 0.0) * height_falloff);
        let fog_dist = max(dist - 3.5, 0.0);
        let fog_amount = clamp(1.0 - exp(-fog_dist * fog_density * height_factor), 0.0, 0.92);
        var inscatter = post.fog_color.rgb;
        let godray = post.atmosphere.w;
        if (godray > 0.001 && post.sun_dir.w > 0.0) {
            let g = clamp(post.fog_color.w, 0.0, 0.92);
            let cos_theta = dot(ray_dir, normalize(post.sun_dir.xyz));
            let phase = (1.0 - g * g) / (4.0 * 3.14159265 * pow(max(1.0 + g * g - 2.0 * g * cos_theta, 0.05), 1.5));
            inscatter += vec3<f32>(1.0, 0.88, 0.68) * phase * godray * 0.45;
        }
        color = mix(color, inscatter, fog_amount);
    }

    // Dual-radius 12-tap soft-knee HDR highlight Bloom (4 inner cardinal @ 1.5 px + 8 outer ring @ 4.0 px).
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

    // RCAS (Robust Contrast-Adaptive Sharpening) for crisp upscaled/TAA edges without ringing halos.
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
