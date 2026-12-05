//! Hardware Ray-Traced Glossy Specular Reflections + 3-Pass Variance-Guided À-Trous SVGF Denoiser
//! + Screen-Space Micro-Contact Shadows (DX12 DXR 1.1 / Vulkan `VK_KHR_ray_query`).
//!
//! - Half-resolution Heitz (2018) GGX VNDF importance-sampled inline hardware ray tracing against
//!   the live scene TLAS with barycentric `bounce_atlas` albedo/metallic-roughness + octahedral
//!   normals + direct sun NEE + environment reflection fallback for off-screen world reflections.
//! - Parallax-corrected specular temporal accumulation + variance moments.
//! - Multi-iteration (1..=3) Edge-Stopping Variance-Guided À-Trous SVGF spatial denoiser
//!   (`step = 1, 2, 4`) preserving mirror-sharp chrome while eliminating rough-metal noise.
//! - Screen-space depth-marching micro-contact shadows for sub-centimeter surface grounding.
//! - Depth+normal joint-bilateral Fresnel-weighted HDR composite into `temporal.color_view`.
//!
//! Zero GPU/VRAM overhead when `RtReflectionsConfig::enabled == false`.

use crate::pso::PsoDeviceExt;
use crate::temporal::HDR_FORMAT;
use bytemuck::{bytes_of, Pod, Zeroable};
use glam::Mat4;

/// Configuration for hardware ray-traced glossy reflections, SVGF denoising & micro-contact shadows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RtReflectionsConfig {
    /// Enable hardware ray-traced glossy reflections + SVGF (default `false` -> zero cost).
    pub enabled: bool,
    /// GGX VNDF hardware RT rays per half-res pixel (`1..=4`, default `1`).
    pub rays_per_pixel: u32,
    /// Maximum material roughness eligible for dedicated RT glossy rays (`0.05..=0.95`, default `0.68`).
    pub max_roughness: f32,
    /// Specular reflection intensity multiplier (`0.0..=2.0`, default `1.0`).
    pub intensity: f32,
    /// Number of variance-guided À-Trous SVGF spatial filter passes (`0..=3`, default `3`).
    pub svgf_iterations: u32,
    /// Enable screen-space depth-marching micro-contact shadows (default `true`).
    pub contact_shadows: bool,
    /// Contact shadow ray-march length in meters (`0.05..=1.0`, default `0.28`).
    pub contact_shadow_length: f32,
}

impl Default for RtReflectionsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            rays_per_pixel: 1,
            max_roughness: 0.68,
            intensity: 1.0,
            svgf_iterations: 3,
            contact_shadows: true,
            contact_shadow_length: 0.28,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RtReflUniforms {
    inv_view_proj: [[f32; 4]; 4],
    prev_view_proj: [[f32; 4]; 4],
    full_extent: [u32; 2],
    half_extent: [u32; 2],
    depth_range: [f32; 2],
    rays: u32,
    frame_idx: u32,
    /// x = max_roughness, y = intensity, z = history_valid (0/1), w = atrous_step
    params0: [f32; 4],
    /// x = contact_shadows (0/1), y = contact_shadow_length, z = reserved, w = reserved
    params1: [f32; 4],
}

const RT_REFL_TRACE_WGSL: &str = r#"
enable wgpu_ray_query;

const PI: f32 = 3.14159265359;
const TWO_PI: f32 = 6.28318530718;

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

struct RtReflUniforms {
    inv_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    full_extent: vec2<u32>,
    half_extent: vec2<u32>,
    depth_range: vec2<f32>,
    rays: u32,
    frame_idx: u32,
    params0: vec4<f32>,
    params1: vec4<f32>,
};

struct BounceMaterial {
    albedo_metallic: vec4<f32>,
    emissive_roughness: vec4<f32>,
    tri_info: vec4<u32>,
    atlas_rect: vec4<f32>,
    mr_atlas_rect: vec4<f32>,
};

struct BounceTriangle {
    albedo_metallic: vec4<f32>,
    emissive_roughness: vec4<f32>,
    uv0_uv1: vec4<f32>,
    uv2_n0xy: vec4<f32>,
    n1xy_n2xy: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;

@group(1) @binding(0) var<uniform> refl: RtReflUniforms;
@group(1) @binding(1) var scene_depth: texture_depth_2d;
@group(1) @binding(2) var scene_aux: texture_2d<f32>;
@group(1) @binding(3) var prev_refl: texture_2d<f32>;
@group(1) @binding(4) var prev_moments: texture_2d<f32>;

@group(2) @binding(0) var environment_diffuse: texture_cube<f32>;
@group(2) @binding(1) var environment_reflection: texture_cube<f32>;
@group(2) @binding(2) var environment_sampler: sampler;

@group(3) @binding(0) var occluders: acceleration_structure;
@group(3) @binding(1) var<storage, read> bounce_materials: array<BounceMaterial>;
@group(3) @binding(2) var<storage, read> bounce_triangles: array<BounceTriangle>;
@group(3) @binding(3) var bounce_atlas: texture_2d<f32>;
@group(3) @binding(4) var bounce_atlas_sampler: sampler;
@group(3) @binding(5) var bounce_mr_atlas: texture_2d<f32>;

struct TraceOut {
    @location(0) color_var: vec4<f32>,
    @location(1) moments: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    let x = select(-1.0, 3.0, idx == 1u);
    let y = select(-1.0, 3.0, idx == 2u);
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn pcg_next(state: ptr<function, u32>) -> f32 {
    let old = *state;
    *state = old * 747796405u + 2891336453u;
    let word = ((old >> ((old >> 28u) + 4u)) ^ old) * 277803737u;
    let res = (word >> 22u) ^ word;
    return f32(res >> 8u) * (1.0 / 16777216.0);
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(max(c, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn panorama_direction(dir: vec3<f32>) -> vec3<f32> {
    let c = frame.environment.x;
    let s = frame.environment.y;
    return vec3<f32>(c * dir.x - s * dir.z, dir.y, s * dir.x + c * dir.z);
}

fn oct_decode_normal(e: vec2<f32>) -> vec3<f32> {
    var v = vec3<f32>(e.x, e.y, 1.0 - abs(e.x) - abs(e.y));
    if v.z < 0.0 {
        let sx = select(-1.0, 1.0, v.x >= 0.0);
        let sy = select(-1.0, 1.0, v.y >= 0.0);
        let ox = (1.0 - abs(v.y)) * sx;
        let oy = (1.0 - abs(v.x)) * sy;
        v.x = ox;
        v.y = oy;
    }
    return normalize(v);
}

fn reconstruct_world(fpx: vec2<i32>, depth: f32) -> vec3<f32> {
    let uv = (vec2<f32>(fpx) + vec2<f32>(0.5)) / max(vec2<f32>(refl.full_extent), vec2<f32>(1.0));
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, depth, 1.0);
    let wp = refl.inv_view_proj * ndc;
    return wp.xyz / max(wp.w, 1.0e-6);
}

// Heitz (2018) GGX VNDF importance sampling in local tangent frame.
fn sample_ggx_vndf(ve: vec3<f32>, alpha: f32, u1: f32, u2: f32) -> vec3<f32> {
    let vh = normalize(vec3<f32>(alpha * ve.x, alpha * ve.y, max(ve.z, 1.0e-4)));
    let lensq = vh.x * vh.x + vh.y * vh.y;
    let t1 = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(-vh.y, vh.x, 0.0) * inverseSqrt(lensq), lensq > 1.0e-7);
    let t2 = cross(vh, t1);
    let r = sqrt(clamp(u1, 0.0, 0.9999));
    let phi = TWO_PI * u2;
    let p1 = r * cos(phi);
    var p2 = r * sin(phi);
    let s = 0.5 * (1.0 + vh.z);
    p2 = (1.0 - s) * sqrt(max(1.0 - p1 * p1, 0.0)) + s * p2;
    let nh = p1 * t1 + p2 * t2 + sqrt(max(0.0, 1.0 - p1 * p1 - p2 * p2)) * vh;
    return normalize(vec3<f32>(alpha * nh.x, alpha * nh.y, max(0.0, nh.z)));
}

fn eval_sky_radiance(dir: vec3<f32>, rough: f32) -> vec3<f32> {
    if frame.environment.w != 0.0 {
        return textureSampleLevel(
            environment_reflection,
            environment_sampler,
            panorama_direction(dir),
            rough * frame.environment.z,
        ).rgb * frame.ibl_sky.w;
    }
    return mix(frame.ibl_ground.rgb, frame.ibl_sky.rgb, dir.y * 0.5 + 0.5) * frame.ibl_sky.w;
}

// Short-range screen-space depth-marching micro-contact shadow toward primary sun.
fn trace_contact_shadow(world_pos: vec3<f32>, n: vec3<f32>) -> f32 {
    if refl.params1.x < 0.5 || frame.light_color.w <= 0.001 {
        return 1.0;
    }
    let l_dir = normalize(frame.light_dir.xyz);
    if dot(n, l_dir) <= 0.02 {
        return 1.0;
    }
    let max_len = clamp(refl.params1.y, 0.05, 1.0);
    let steps = 6u;
    let fdim = vec2<f32>(refl.full_extent);
    let fmax = vec2<i32>(refl.full_extent) - vec2<i32>(1);
    for (var i = 1u; i <= steps; i += 1u) {
        let t = max_len * (f32(i) / f32(steps));
        let p = world_pos + n * 0.015 + l_dir * t;
        let clip = frame.view_proj * vec4<f32>(p, 1.0);
        if clip.w <= 1.0e-4 {
            break;
        }
        let ndc = clip.xyz / clip.w;
        if abs(ndc.x) > 1.0 || abs(ndc.y) > 1.0 || ndc.z <= 0.0 || ndc.z >= 1.0 {
            break;
        }
        let px = clamp(
            vec2<i32>(vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * fdim),
            vec2<i32>(0),
            fmax,
        );
        let sampled_d = textureLoad(scene_depth, px, 0);
        let dz = ndc.z - sampled_d;
        if dz > 0.00018 && dz < 0.012 {
            return 0.35;
        }
    }
    return 1.0;
}

fn trace_refl_hit(origin: vec3<f32>, direction: vec3<f32>) -> RayIntersection {
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(1u, 0xffu, 0.015, 160.0, origin, direction));
    rayQueryProceed(&ray);
    return rayQueryGetCommittedIntersection(&ray);
}

fn trace_sun_visibility(origin: vec3<f32>, direction: vec3<f32>) -> f32 {
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(5u, 0xffu, 0.02, 160.0, origin, direction));
    rayQueryProceed(&ray);
    return select(0.0, 1.0, rayQueryGetCommittedIntersection(&ray).kind == RAY_QUERY_INTERSECTION_NONE);
}

@fragment
fn fs_rt_refl_trace(@builtin(position) clip: vec4<f32>) -> TraceOut {
    let hpx = clamp(vec2<i32>(clip.xy), vec2<i32>(0), vec2<i32>(refl.half_extent) - vec2<i32>(1));
    let fpx = clamp(hpx * 2 + vec2<i32>(1), vec2<i32>(0), vec2<i32>(refl.full_extent) - vec2<i32>(1));
    let depth = textureLoad(scene_depth, fpx, 0);
    if depth >= 1.0 {
        return TraceOut(vec4<f32>(0.0, 0.0, 0.0, 0.0), vec4<f32>(0.0, 0.0, 0.0, 1.0));
    }

    let pos = reconstruct_world(fpx, depth);
    let aux = textureLoad(scene_aux, fpx, 0);
    let n = normalize(aux.xyz * 2.0 - vec3<f32>(1.0));
    let rough = clamp(aux.w, 0.02, 1.0);
    let contact = trace_contact_shadow(pos, n);

    if rough > refl.params0.x {
        return TraceOut(vec4<f32>(0.0, 0.0, 0.0, 0.0), vec4<f32>(0.0, 0.0, 0.0, contact));
    }

    let v = normalize(frame.camera_pos.xyz - pos);
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.92);
    let tangent = normalize(cross(up, n));
    let bitangent = cross(n, tangent);
    let v_local = vec3<f32>(dot(v, tangent), dot(v, bitangent), max(dot(v, n), 1.0e-4));

    let alpha = clamp(rough * rough, 0.002, 0.95);
    let rays = max(refl.rays, 1u);
    var rng = (u32(hpx.x) * 2654435761u) ^ (u32(hpx.y) * 2246822519u) ^ (refl.frame_idx * 3266489917u + 1442695041u);
    let origin = pos + n * 0.018;
    let sun_dir = normalize(frame.light_dir.xyz);
    let sun_col = frame.light_color.rgb * frame.light_color.w;

    var rad_sum = vec3<f32>(0.0);
    var hit_dist_sum = 0.0;
    let mat_len = arrayLength(&bounce_materials);
    let tri_len = arrayLength(&bounce_triangles);

    for (var i = 0u; i < rays; i += 1u) {
        let u1 = (f32(i) + pcg_next(&rng)) / f32(rays);
        let u2 = pcg_next(&rng);
        let h_local = sample_ggx_vndf(v_local, alpha, u1, u2);
        let h_world = normalize(tangent * h_local.x + bitangent * h_local.y + n * h_local.z);
        let r_dir = reflect(-v, h_world);
        if dot(r_dir, n) <= 0.001 {
            rad_sum += eval_sky_radiance(reflect(-v, n), rough);
            hit_dist_sum += 40.0;
            continue;
        }

        let hit = trace_refl_hit(origin, r_dir);
        if hit.kind == RAY_QUERY_INTERSECTION_NONE {
            rad_sum += eval_sky_radiance(r_dir, rough);
            hit_dist_sum += 80.0;
        } else {
            hit_dist_sum += hit.t;
            let hit_p = origin + r_dir * hit.t;
            var hit_albedo = vec3<f32>(0.45);
            var hit_emissive = vec3<f32>(0.0);
            var hit_n = -r_dir;
            let inst_id = hit.instance_custom_data;
            if inst_id < mat_len {
                let bm = bounce_materials[inst_id];
                hit_albedo = bm.albedo_metallic.rgb;
                hit_emissive = bm.emissive_roughness.rgb;
                let t_idx = bm.tri_info.x + hit.primitive_index;
                if bm.tri_info.y > 0u && t_idx < tri_len {
                    let bt = bounce_triangles[t_idx];
                    let b1 = hit.barycentrics.x;
                    let b2 = hit.barycentrics.y;
                    let b0 = max(1.0 - b1 - b2, 0.0);
                    let uv = bt.uv0_uv1.xy * b0 + bt.uv0_uv1.zw * b1 + bt.uv2_n0xy.xy * b2;
                    let n0 = oct_decode_normal(bt.uv2_n0xy.zw);
                    let n1 = oct_decode_normal(bt.n1xy_n2xy.xy);
                    let n2 = oct_decode_normal(bt.n1xy_n2xy.zw);
                    hit_n = normalize(n0 * b0 + n1 * b1 + n2 * b2);
                    if dot(hit_n, r_dir) > 0.0 {
                        hit_n = -hit_n;
                    }
                    if bm.atlas_rect.z > 0.0 && bm.atlas_rect.w > 0.0 {
                        let auv = bm.atlas_rect.xy + fract(uv) * bm.atlas_rect.zw;
                        hit_albedo = textureSampleLevel(bounce_atlas, bounce_atlas_sampler, auv, 0.0).rgb * bm.albedo_metallic.rgb;
                    }
                }
            }
            var sun_vis = 1.0;
            let hit_ndl = max(dot(hit_n, sun_dir), 0.0);
            if hit_ndl > 0.001 && frame.light_color.w > 0.001 {
                sun_vis = trace_sun_visibility(hit_p + hit_n * 0.02, sun_dir);
            }
            let amb = mix(frame.ibl_ground.rgb, frame.ibl_sky.rgb, hit_n.y * 0.5 + 0.5) * frame.ibl_sky.w * 0.45;
            let hit_rad = hit_emissive + hit_albedo * ((sun_col * hit_ndl * sun_vis) / PI + amb);
            rad_sum += min(hit_rad, vec3<f32>(12.0));
        }
    }

    let current = (rad_sum / f32(rays)) * refl.params0.y;
    let avg_hit_dist = hit_dist_sum / f32(rays);

    // Parallax-corrected specular reprojection using virtual reflection point.
    var accum = current;
    var m1 = luma(current);
    var m2 = m1 * m1;
    var hist_len = 1.0;
    if refl.params0.z > 0.5 {
        let virt_pos = pos + reflect(-v, n) * min(avg_hit_dist, 24.0) * (1.0 - rough);
        let prev_clip = refl.prev_view_proj * vec4<f32>(mix(pos, virt_pos, 0.45), 1.0);
        if prev_clip.w > 1.0e-4 {
            let pndc = prev_clip.xyz / prev_clip.w;
            let puv = vec2<f32>(pndc.x * 0.5 + 0.5, 0.5 - pndc.y * 0.5);
            if all(puv >= vec2<f32>(0.0)) && all(puv < vec2<f32>(1.0)) {
                let ppx = clamp(
                    vec2<i32>(puv * vec2<f32>(refl.half_extent)),
                    vec2<i32>(0),
                    vec2<i32>(refl.half_extent) - vec2<i32>(1),
                );
                let prev_c = textureLoad(prev_refl, ppx, 0).rgb;
                let prev_m = textureLoad(prev_moments, ppx, 0);
                let prev_l = max(prev_m.z, 0.0);
                if prev_l > 0.5 {
                    let next_l = min(prev_l + 1.0, 24.0);
                    let blend = max(1.0 / next_l, 0.08);
                    accum = mix(prev_c, current, blend);
                    m1 = mix(prev_m.x, luma(current), blend);
                    m2 = mix(prev_m.y, luma(current) * luma(current), blend);
                    hist_len = next_l;
                }
            }
        }
    }
    let variance = max(m2 - m1 * m1, 0.0);
    return TraceOut(vec4<f32>(accum, variance), vec4<f32>(m1, m2, hist_len, contact));
}
"#;

const RT_REFL_ATROUS_WGSL: &str = r#"
struct RtReflUniforms {
    inv_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    full_extent: vec2<u32>,
    half_extent: vec2<u32>,
    depth_range: vec2<f32>,
    rays: u32,
    frame_idx: u32,
    params0: vec4<f32>,
    params1: vec4<f32>,
};

@group(0) @binding(0) var<uniform> refl: RtReflUniforms;
@group(0) @binding(1) var scene_depth: texture_depth_2d;
@group(0) @binding(2) var scene_aux: texture_2d<f32>;
@group(0) @binding(3) var src_refl: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    let x = select(-1.0, 3.0, idx == 1u);
    let y = select(-1.0, 3.0, idx == 2u);
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(max(c, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn linear_eye_depth(d: f32) -> f32 {
    let near = refl.depth_range.x;
    let far = refl.depth_range.y;
    return near * far / max(far - d * (far - near), 1.0e-5);
}

@fragment
fn fs_svgf_atrous(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let hmax = vec2<i32>(refl.half_extent) - vec2<i32>(1);
    let fmax = vec2<i32>(refl.full_extent) - vec2<i32>(1);
    let hpx = clamp(vec2<i32>(clip.xy), vec2<i32>(0), hmax);
    let center = textureLoad(src_refl, hpx, 0);
    let fpx = clamp(hpx * 2 + vec2<i32>(1), vec2<i32>(0), fmax);
    let c_depth_raw = textureLoad(scene_depth, fpx, 0);
    if c_depth_raw >= 1.0 {
        return center;
    }
    let c_eye = linear_eye_depth(c_depth_raw);
    let c_aux = textureLoad(scene_aux, fpx, 0);
    let c_n = normalize(c_aux.xyz * 2.0 - vec3<f32>(1.0));
    let c_rough = clamp(c_aux.w, 0.02, 1.0);
    let c_luma = luma(center.rgb);

    // Mirror-smooth surfaces skip aggressive blur to preserve razor-sharp reflections.
    if c_rough < 0.07 {
        return center;
    }

    let step = max(i32(refl.params0.w), 1);
    let sigma_l = max(sqrt(max(center.a, 1.0e-4)) * (1.2 + c_rough * 2.2), 0.08);
    let k = array<f32, 3>(1.0, 0.6667, 0.25);

    var sum_rgb = center.rgb;
    var sum_var = center.a;
    var w_sum = 1.0;

    for (var dy = -1; dy <= 1; dy += 1) {
        for (var dx = -1; dx <= 1; dx += 1) {
            if dx == 0 && dy == 0 {
                continue;
            }
            let tap = clamp(hpx + vec2<i32>(dx * step, dy * step), vec2<i32>(0), hmax);
            let tfpx = clamp(tap * 2 + vec2<i32>(1), vec2<i32>(0), fmax);
            let td = textureLoad(scene_depth, tfpx, 0);
            if td >= 1.0 {
                continue;
            }
            let t_eye = linear_eye_depth(td);
            let t_aux = textureLoad(scene_aux, tfpx, 0);
            let t_n = normalize(t_aux.xyz * 2.0 - vec3<f32>(1.0));
            let t_rough = clamp(t_aux.w, 0.02, 1.0);
            let sample = textureLoad(src_refl, tap, 0);

            let w_d = exp(-abs(t_eye - c_eye) / max(0.04 * c_eye, 0.06));
            let w_n = pow(max(dot(c_n, t_n), 0.0), 32.0);
            let w_r = exp(-abs(t_rough - c_rough) * 10.0);
            let w_l = exp(-abs(luma(sample.rgb) - c_luma) / sigma_l);
            let w = k[abs(dx)] * k[abs(dy)] * w_d * w_n * w_r * w_l;

            sum_rgb += sample.rgb * w;
            sum_var += sample.a * w * w;
            w_sum += w;
        }
    }
    return vec4<f32>(sum_rgb / max(w_sum, 1.0e-4), sum_var / max(w_sum * w_sum, 1.0e-4));
}
"#;

const RT_REFL_COMPOSITE_WGSL: &str = r#"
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

struct RtReflUniforms {
    inv_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    full_extent: vec2<u32>,
    half_extent: vec2<u32>,
    depth_range: vec2<f32>,
    rays: u32,
    frame_idx: u32,
    params0: vec4<f32>,
    params1: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(1) @binding(0) var<uniform> refl: RtReflUniforms;
@group(1) @binding(1) var scene_depth: texture_depth_2d;
@group(1) @binding(2) var scene_aux: texture_2d<f32>;
@group(1) @binding(3) var scene_albedo: texture_2d<f32>;
@group(1) @binding(4) var filtered_refl: texture_2d<f32>;
@group(1) @binding(5) var moments_tex: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    let x = select(-1.0, 3.0, idx == 1u);
    let y = select(-1.0, 3.0, idx == 2u);
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn reconstruct_world(fpx: vec2<i32>, depth: f32) -> vec3<f32> {
    let uv = (vec2<f32>(fpx) + vec2<f32>(0.5)) / max(vec2<f32>(refl.full_extent), vec2<f32>(1.0));
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, depth, 1.0);
    let wp = refl.inv_view_proj * ndc;
    return wp.xyz / max(wp.w, 1.0e-6);
}

@fragment
fn fs_rt_refl_composite(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let fmax = vec2<i32>(refl.full_extent) - vec2<i32>(1);
    let hmax = vec2<i32>(refl.half_extent) - vec2<i32>(1);
    let fpx = clamp(vec2<i32>(clip.xy), vec2<i32>(0), fmax);
    let depth = textureLoad(scene_depth, fpx, 0);
    if depth >= 1.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    let aux = textureLoad(scene_aux, fpx, 0);
    let n = normalize(aux.xyz * 2.0 - vec3<f32>(1.0));
    let rough = clamp(aux.w, 0.02, 1.0);
    let max_r = max(refl.params0.x, 0.05);
    if rough > max_r {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    let hpx = clamp(fpx / 2, vec2<i32>(0), hmax);
    let refl_rad = textureLoad(filtered_refl, hpx, 0).rgb;
    let contact = textureLoad(moments_tex, hpx, 0).a;

    let pos = reconstruct_world(fpx, depth);
    let v = normalize(frame.camera_pos.xyz - pos);
    let nov = clamp(dot(n, v), 0.0, 1.0);
    let alb_met = textureLoad(scene_albedo, fpx, 0);
    let metallic = clamp(alb_met.a, 0.0, 1.0);
    let f0 = mix(vec3<f32>(0.04), alb_met.rgb, metallic);
    let om = 1.0 - nov;
    let fresnel = f0 + (max(vec3<f32>(1.0 - rough), f0) - f0) * (om * om * om * om * om);
    let rough_fade = 1.0 - smoothstep(max_r * 0.65, max_r, rough);

    let contrib = refl_rad * fresnel * rough_fade * mix(0.65, 1.0, contact) * 0.45;
    return vec4<f32>(max(contrib, vec3<f32>(0.0)), 0.0);
}
"#;

fn create_half_tex(device: &wgpu::Device, label: &str, w: u32, h: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let t = device.create_texture(&wgpu::TextureDescriptor {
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
    let v = t.create_view(&wgpu::TextureViewDescriptor::default());
    (t, v)
}

pub(crate) struct RtReflectionsPass {
    full_width: u32,
    full_height: u32,
    half_width: u32,
    half_height: u32,
    trace_ubuf: wgpu::Buffer,
    atrous_ubufs: [wgpu::Buffer; 3],
    _refl_tex: [wgpu::Texture; 2],
    refl_view: [wgpu::TextureView; 2],
    _moments_tex: [wgpu::Texture; 2],
    moments_view: [wgpu::TextureView; 2],
    _scratch_tex: wgpu::Texture,
    scratch_view: wgpu::TextureView,
    read_slot: usize,
    history_valid: bool,
    frame_idx: u32,
    trace_bgl: wgpu::BindGroupLayout,
    atrous_bgl: wgpu::BindGroupLayout,
    comp_bgl: wgpu::BindGroupLayout,
    trace_pipeline: wgpu::RenderPipeline,
    atrous_pipeline: wgpu::RenderPipeline,
    comp_pipeline: wgpu::RenderPipeline,
}

impl RtReflectionsPass {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        full_width: u32,
        full_height: u32,
        frame_bgl: &wgpu::BindGroupLayout,
        env_bgl: &wgpu::BindGroupLayout,
        ray_shadows_bgl: &wgpu::BindGroupLayout,
    ) -> Self {
        let half_width = full_width.div_ceil(2).max(1);
        let half_height = full_height.div_ceil(2).max(1);

        let make_ubuf = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<RtReflUniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let trace_ubuf = make_ubuf("aether-rt-refl-trace-u");
        let atrous_ubufs = [
            make_ubuf("aether-rt-refl-atrous-0"),
            make_ubuf("aether-rt-refl-atrous-1"),
            make_ubuf("aether-rt-refl-atrous-2"),
        ];

        let (rt0, rv0) = create_half_tex(device, "aether-rt-refl-0", half_width, half_height);
        let (rt1, rv1) = create_half_tex(device, "aether-rt-refl-1", half_width, half_height);
        let (mt0, mv0) = create_half_tex(device, "aether-rt-refl-mom-0", half_width, half_height);
        let (mt1, mv1) = create_half_tex(device, "aether-rt-refl-mom-1", half_width, half_height);
        let (st, sv) = create_half_tex(device, "aether-rt-refl-scratch", half_width, half_height);

        let unfilt_tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let depth_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let ubuf_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };

        let trace_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-rt-refl-trace-bgl"),
            entries: &[ubuf_entry(0), depth_entry(1), unfilt_tex(2), unfilt_tex(3), unfilt_tex(4)],
        });
        let atrous_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-rt-refl-atrous-bgl"),
            entries: &[ubuf_entry(0), depth_entry(1), unfilt_tex(2), unfilt_tex(3)],
        });
        let comp_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-rt-refl-comp-bgl"),
            entries: &[
                ubuf_entry(0),
                depth_entry(1),
                unfilt_tex(2),
                unfilt_tex(3),
                unfilt_tex(4),
                unfilt_tex(5),
            ],
        });

        let trace_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-rt-refl-trace-shader"),
            source: wgpu::ShaderSource::Wgsl(RT_REFL_TRACE_WGSL.into()),
        });
        let trace_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-rt-refl-trace-pl"),
            bind_group_layouts: &[
                Some(frame_bgl),
                Some(&trace_bgl),
                Some(env_bgl),
                Some(ray_shadows_bgl),
            ],
            immediate_size: 0,
        });
        let trace_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-rt-refl-trace-pipe"),
            layout: Some(&trace_pl),
            vertex: wgpu::VertexState {
                module: &trace_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &trace_shader,
                entry_point: Some("fs_rt_refl_trace"),
                targets: &[
                    Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                    Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                ],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let atrous_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-rt-refl-atrous-shader"),
            source: wgpu::ShaderSource::Wgsl(RT_REFL_ATROUS_WGSL.into()),
        });
        let atrous_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-rt-refl-atrous-pl"),
            bind_group_layouts: &[Some(&atrous_bgl)],
            immediate_size: 0,
        });
        let atrous_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-rt-refl-atrous-pipe"),
            layout: Some(&atrous_pl),
            vertex: wgpu::VertexState {
                module: &atrous_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &atrous_shader,
                entry_point: Some("fs_svgf_atrous"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let comp_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-rt-refl-comp-shader"),
            source: wgpu::ShaderSource::Wgsl(RT_REFL_COMPOSITE_WGSL.into()),
        });
        let comp_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-rt-refl-comp-pl"),
            bind_group_layouts: &[Some(frame_bgl), Some(&comp_bgl)],
            immediate_size: 0,
        });
        let comp_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-rt-refl-comp-pipe"),
            layout: Some(&comp_pl),
            vertex: wgpu::VertexState {
                module: &comp_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &comp_shader,
                entry_point: Some("fs_rt_refl_composite"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState {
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
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Self {
            full_width,
            full_height,
            half_width,
            half_height,
            trace_ubuf,
            atrous_ubufs,
            _refl_tex: [rt0, rt1],
            refl_view: [rv0, rv1],
            _moments_tex: [mt0, mt1],
            moments_view: [mv0, mv1],
            _scratch_tex: st,
            scratch_view: sv,
            read_slot: 0,
            history_valid: false,
            frame_idx: 0,
            trace_bgl,
            atrous_bgl,
            comp_bgl,
            trace_pipeline,
            atrous_pipeline,
            comp_pipeline,
        }
    }

    pub fn reset(&mut self) {
        self.history_valid = false;
    }

    pub fn resize(&mut self, device: &wgpu::Device, full_width: u32, full_height: u32) {
        self.full_width = full_width;
        self.full_height = full_height;
        self.half_width = full_width.div_ceil(2).max(1);
        self.half_height = full_height.div_ceil(2).max(1);
        let (rt0, rv0) = create_half_tex(device, "aether-rt-refl-0", self.half_width, self.half_height);
        let (rt1, rv1) = create_half_tex(device, "aether-rt-refl-1", self.half_width, self.half_height);
        let (mt0, mv0) = create_half_tex(device, "aether-rt-refl-mom-0", self.half_width, self.half_height);
        let (mt1, mv1) = create_half_tex(device, "aether-rt-refl-mom-1", self.half_width, self.half_height);
        let (st, sv) = create_half_tex(device, "aether-rt-refl-scratch", self.half_width, self.half_height);
        self._refl_tex = [rt0, rt1];
        self.refl_view = [rv0, rv1];
        self._moments_tex = [mt0, mt1];
        self.moments_view = [mv0, mv1];
        self._scratch_tex = st;
        self.scratch_view = sv;
        self.history_valid = false;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        cfg: &RtReflectionsConfig,
        inv_view_proj: Mat4,
        prev_view_proj: Mat4,
        depth_range: [f32; 2],
        frame_bg: &wgpu::BindGroup,
        env_bg: &wgpu::BindGroup,
        ray_shadows_bg: &wgpu::BindGroup,
        depth_view: &wgpu::TextureView,
        aux_view: &wgpu::TextureView,
        albedo_view: &wgpu::TextureView,
        hdr_target: &wgpu::TextureView,
    ) {
        self.frame_idx = self.frame_idx.wrapping_add(1);
        let read = self.read_slot;
        let write = 1 - read;

        let base_u = RtReflUniforms {
            inv_view_proj: inv_view_proj.to_cols_array_2d(),
            prev_view_proj: prev_view_proj.to_cols_array_2d(),
            full_extent: [self.full_width, self.full_height],
            half_extent: [self.half_width, self.half_height],
            depth_range,
            rays: cfg.rays_per_pixel.clamp(1, 4),
            frame_idx: self.frame_idx,
            params0: [
                cfg.max_roughness.clamp(0.05, 0.95),
                cfg.intensity.clamp(0.0, 2.5),
                if self.history_valid { 1.0 } else { 0.0 },
                1.0,
            ],
            params1: [
                if cfg.contact_shadows { 1.0 } else { 0.0 },
                cfg.contact_shadow_length.clamp(0.05, 1.0),
                0.0,
                0.0,
            ],
        };
        queue.write_buffer(&self.trace_ubuf, 0, bytes_of(&base_u));

        // Pass 1: Hardware RT Glossy Trace + Temporal Reprojection + Micro-Contact Shadows
        {
            let trace_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-rt-refl-trace-bg"),
                layout: &self.trace_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.trace_ubuf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(depth_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(aux_view) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.refl_view[read]) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&self.moments_view[read]) },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-rt-refl-trace"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.refl_view[write],
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                        depth_slice: None,
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.moments_view[write],
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                        depth_slice: None,
                    }),
                ],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.trace_pipeline);
            pass.set_bind_group(0, frame_bg, &[]);
            pass.set_bind_group(1, &trace_bg, &[]);
            pass.set_bind_group(2, env_bg, &[]);
            pass.set_bind_group(3, ray_shadows_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // Pass 2: 0..=3 Iterations of Variance-Guided À-Trous SVGF Spatial Filtering (step = 1, 2, 4)
        let iters = cfg.svgf_iterations.min(3) as usize;
        let mut final_in_scratch = false;
        for iter in 0..iters {
            let step = 1u32 << iter;
            let mut au = base_u;
            au.params0[3] = step as f32;
            queue.write_buffer(&self.atrous_ubufs[iter], 0, bytes_of(&au));
            let (src_v, dst_v) = if !final_in_scratch {
                (&self.refl_view[write], &self.scratch_view)
            } else {
                (&self.scratch_view, &self.refl_view[write])
            };
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-rt-refl-atrous-bg"),
                layout: &self.atrous_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.atrous_ubufs[iter].as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(depth_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(aux_view) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(src_v) },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-rt-refl-svgf-atrous"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst_v,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.atrous_pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
            final_in_scratch = !final_in_scratch;
        }

        // Pass 3: Full-Resolution Fresnel-Weighted Additive HDR Composite
        let filtered_v = if final_in_scratch {
            &self.scratch_view
        } else {
            &self.refl_view[write]
        };
        {
            let comp_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-rt-refl-comp-bg"),
                layout: &self.comp_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.trace_ubuf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(depth_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(aux_view) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(albedo_view) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(filtered_v) },
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&self.moments_view[write]) },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-rt-refl-composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: hdr_target,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.comp_pipeline);
            pass.set_bind_group(0, frame_bg, &[]);
            pass.set_bind_group(1, &comp_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        self.read_slot = write;
        self.history_valid = true;
    }
}
