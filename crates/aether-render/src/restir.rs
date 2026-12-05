//! Aether ReSTIR DI/GI & 4-Cascade World-Space Spatial Hash Radiance Cache.
//!
//! Handles up to 4,096 arbitrary dynamic point/spot/emissive emitters in O(1) rays per pixel
//! using Resampled Importance Sampling (RIS), Temporal Reservoir Reuse (M<=20), Spatial
//! 4-Neighbor Reservoir Reuse, Full Multi-Bounce ReSTIR Indirect GI (`GiReservoirGpu` with
//! secondary HW RT hemisphere bounce + Jacobian solid-angle resampling), and a 262,144-cell
//! decaying normal-aware 4-cascade World-Space Spatial Hash Radiance Cache.

use crate::pso::PsoDeviceExt;
use crate::{temporal::HDR_FORMAT, RenderError};
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::Mat4;
use wgpu::util::DeviceExt;

pub const MAX_DYNAMIC_LIGHTS: usize = 4096;
pub const RADIANCE_CACHE_CELLS: usize = 262_144;

const RESTIR_WGSL: &str = include_str!("restir.wgsl");

const RESTIR_VIS_STUB: &str = r#"
fn restir_visibility(origin: vec3<f32>, dir: vec3<f32>, max_dist: f32) -> f32 {
    return 1.0;
}
fn restir_trace_bounce(origin: vec3<f32>, dir: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, -1.0);
}
"#;

const RESTIR_VIS_RT: &str = r#"
@group(1) @binding(0) var occluders: acceleration_structure;
fn restir_visibility(origin: vec3<f32>, dir: vec3<f32>, max_dist: f32) -> f32 {
    let t_max = max(max_dist - 0.03, 0.01);
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(5u, 0xffu, 0.015, t_max, origin, dir));
    rayQueryProceed(&ray);
    return select(0.0, 1.0, rayQueryGetCommittedIntersection(&ray).kind == RAY_QUERY_INTERSECTION_NONE);
}
fn restir_trace_bounce(origin: vec3<f32>, dir: vec3<f32>) -> vec4<f32> {
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(1u, 0xffu, 0.02, 80.0, origin, dir));
    rayQueryProceed(&ray);
    let hit = rayQueryGetCommittedIntersection(&ray);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        return vec4<f32>(0.0, 0.0, 0.0, -1.0);
    }
    return vec4<f32>(origin + dir * hit.t, hit.t);
}
"#;

const RESTIR_SCREEN_BODY: &str = r#"
struct RestirScreenUniforms {
    inv_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    camera_pos_time: vec4<f32>,
    extent_counts: vec4<u32>,
    params: vec4<f32>,
};

struct DynamicLightGpu {
    position_radius: vec4<f32>,
    color_intensity: vec4<f32>,
    normal_area: vec4<f32>,
};

struct ReservoirGpu {
    sample_idx: u32,
    m_count: f32,
    w_sum: f32,
    w_out: f32,
    target_pdf: f32,
    pos_x: f32,
    pos_y: f32,
    pos_z: f32,
};

struct GiReservoirGpu {
    hit_pos_dist: vec4<f32>,
    hit_normal_m: vec4<f32>,
    radiance_wsum: vec4<f32>,
    wout_pdf_vis: vec4<f32>,
};

struct RadianceCellGpu {
    key_hash: atomic<u32>,
    rad_r: atomic<u32>,
    rad_g: atomic<u32>,
    rad_b: atomic<u32>,
    sample_count: atomic<u32>,
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

const CACHE_SIZE: u32 = 262144u;
const CACHE_MASK: u32 = 262143u;
const PI: f32 = 3.14159265359;

@group(0) @binding(0) var<uniform> u: RestirScreenUniforms;
@group(0) @binding(1) var<storage, read> lights: array<DynamicLightGpu>;
@group(0) @binding(2) var scene_depth: texture_depth_2d;
@group(0) @binding(3) var scene_aux: texture_2d<f32>;
@group(0) @binding(4) var<storage, read> prev_reservoirs: array<ReservoirGpu>;
@group(0) @binding(5) var<storage, read_write> curr_reservoirs: array<ReservoirGpu>;
@group(0) @binding(6) var<storage, read_write> radiance_cache: array<RadianceCellGpu>;
@group(0) @binding(7) var out_tex: texture_storage_2d<rgba16float, write>;
@group(0) @binding(8) var scene_albedo: texture_2d<f32>;
@group(0) @binding(9) var<storage, read> prev_gi_reservoirs: array<GiReservoirGpu>;
@group(0) @binding(10) var<storage, read_write> curr_gi_reservoirs: array<GiReservoirGpu>;

fn pcg_hash(v_in: u32) -> u32 {
    var state = v_in * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn rand01(seed: ptr<function, u32>) -> f32 {
    *seed = pcg_hash(*seed);
    return f32(*seed) * 2.3283064e-10;
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(max(c, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn reconstruct_world(px: u32, py: u32, depth: f32) -> vec3<f32> {
    let dims = vec2<f32>(f32(u.extent_counts.x), f32(u.extent_counts.y));
    let uv = (vec2<f32>(f32(px), f32(py)) + vec2<f32>(0.5)) / max(dims, vec2<f32>(1.0));
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, depth, 1.0);
    let wp = u.inv_view_proj * ndc;
    return wp.xyz / max(wp.w, 1.0e-6);
}

fn eval_screen_light(
    world_pos: vec3<f32>,
    n: vec3<f32>,
    roughness: f32,
    albedo: vec3<f32>,
    metallic: f32,
    li: u32,
) -> vec3<f32> {
    let light = lights[li];
    let to_l = light.position_radius.xyz - world_pos;
    let d_sq = dot(to_l, to_l);
    let rad = max(light.position_radius.w, 0.05);
    if d_sq >= rad * rad || d_sq < 1.0e-5 {
        return vec3<f32>(0.0);
    }
    let d = sqrt(d_sq);
    let l_dir = to_l / d;
    let ndl = max(dot(n, l_dir), 0.0);
    if ndl <= 0.0 {
        return vec3<f32>(0.0);
    }
    var emit_cos = 1.0;
    if light.normal_area.w > 0.0 {
        emit_cos = max(dot(normalize(light.normal_area.xyz), -l_dir), 0.0);
        if emit_cos <= 0.0 {
            return vec3<f32>(0.0);
        }
    }
    let ratio = d / rad;
    let r2 = ratio * ratio;
    let win = max(1.0 - r2 * r2, 0.0);
    let atten = (win * win) / (d_sq + 0.25) * emit_cos;

    let v = normalize(u.camera_pos_time.xyz - world_pos);
    let h = normalize(v + l_dir);
    let rough = max(roughness, 0.06);
    let a = rough * rough;
    let a2 = a * a;
    let noh = max(dot(n, h), 0.0);
    let d_den = (noh * a2 - noh) * noh + 1.0;
    let D = a2 / (PI * d_den * d_den + 1.0e-6);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let om = clamp(1.0 - max(dot(v, h), 0.0), 0.0, 1.0);
    let F = f0 + (vec3<f32>(1.0) - f0) * (om * om * om * om * om);
    let kd = (vec3<f32>(1.0) - F) * (1.0 - metallic);
    let nov = max(dot(n, v), 1.0e-4);
    let ggx_v = ndl * sqrt(nov * nov * (1.0 - a2) + a2);
    let ggx_l = nov * sqrt(ndl * ndl * (1.0 - a2) + a2);
    let vis_smith = 0.5 / max(ggx_v + ggx_l, 1.0e-5);
    let spec = F * (D * vis_smith);
    let brdf = kd * (albedo / PI) + spec;
    return brdf * light.color_intensity.rgb * light.color_intensity.w * atten * ndl;
}

fn spatial_cache_key(pos: vec3<f32>, normal: vec3<f32>) -> vec2<u32> {
    let dist = length(pos - u.camera_pos_time.xyz);
    var cascade = 0u;
    var cell_size = 0.25;
    if dist > 48.0 {
        cascade = 3u;
        cell_size = 16.0;
    } else if dist > 16.0 {
        cascade = 2u;
        cell_size = 4.0;
    } else if dist > 4.0 {
        cascade = 1u;
        cell_size = 1.0;
    }
    let q = vec3<i32>(floor(pos / cell_size));
    let an = abs(normal);
    var n_axis = 0u;
    if an.x >= an.y && an.x >= an.z {
        n_axis = select(1u, 0u, normal.x >= 0.0);
    } else if an.y >= an.z {
        n_axis = select(3u, 2u, normal.y >= 0.0);
    } else {
        n_axis = select(5u, 4u, normal.z >= 0.0);
    }
    let h1 = pcg_hash(bitcast<u32>(q.x) ^ (bitcast<u32>(q.y) * 73856093u) ^ (bitcast<u32>(q.z) * 19349663u) ^ (cascade << 24u) ^ (n_axis << 27u));
    let sig = max(pcg_hash(h1 ^ 0x9E3779B9u), 1u);
    return vec2<u32>(h1 & CACHE_MASK, sig);
}

fn decay_u32(val: u32) -> u32 {
    return ((val >> 8u) * 224u) + (((val & 255u) * 224u) >> 8u);
}

@compute @workgroup_size(256, 1, 1)
fn cs_cache_decay(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if idx >= CACHE_SIZE {
        return;
    }
    let cnt = atomicLoad(&radiance_cache[idx].sample_count);
    if cnt == 0u {
        return;
    }
    let new_cnt = (cnt >> 8u) * 224u + (((cnt & 255u) * 224u) >> 8u);
    if new_cnt <= 2u {
        atomicStore(&radiance_cache[idx].key_hash, 0u);
        atomicStore(&radiance_cache[idx].rad_r, 0u);
        atomicStore(&radiance_cache[idx].rad_g, 0u);
        atomicStore(&radiance_cache[idx].rad_b, 0u);
        atomicStore(&radiance_cache[idx].sample_count, 0u);
    } else {
        let r_val = atomicLoad(&radiance_cache[idx].rad_r);
        let g_val = atomicLoad(&radiance_cache[idx].rad_g);
        let b_val = atomicLoad(&radiance_cache[idx].rad_b);
        atomicStore(&radiance_cache[idx].rad_r, (r_val >> 8u) * 196u + (((r_val & 255u) * 196u) >> 8u));
        atomicStore(&radiance_cache[idx].rad_g, (g_val >> 8u) * 196u + (((g_val & 255u) * 196u) >> 8u));
        atomicStore(&radiance_cache[idx].rad_b, (b_val >> 8u) * 196u + (((b_val & 255u) * 196u) >> 8u));
        atomicStore(&radiance_cache[idx].sample_count, new_cnt);
    }
}

fn cache_inject(pos: vec3<f32>, normal: vec3<f32>, rad: vec3<f32>) {
    let ks = spatial_cache_key(pos, normal);
    let base_idx = ks.x;
    let sig = ks.y;
    let q_rad = vec3<u32>(clamp(rad * 1024.0, vec3<f32>(0.0), vec3<f32>(65535.0)));
    for (var probe = 0u; probe < 4u; probe += 1u) {
        let slot = (base_idx + probe) & CACHE_MASK;
        let existing = atomicLoad(&radiance_cache[slot].key_hash);
        if existing == 0u || existing == sig {
            if existing == 0u {
                atomicStore(&radiance_cache[slot].key_hash, sig);
            }
            let cnt = atomicAdd(&radiance_cache[slot].sample_count, 1u);
            if cnt < 256u {
                atomicAdd(&radiance_cache[slot].rad_r, q_rad.r);
                atomicAdd(&radiance_cache[slot].rad_g, q_rad.g);
                atomicAdd(&radiance_cache[slot].rad_b, q_rad.b);
            }
            return;
        }
    }
}

fn cache_query(pos: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    let ks = spatial_cache_key(pos, normal);
    let base_idx = ks.x;
    let sig = ks.y;
    for (var probe = 0u; probe < 4u; probe += 1u) {
        let slot = (base_idx + probe) & CACHE_MASK;
        if atomicLoad(&radiance_cache[slot].key_hash) == sig {
            let cnt = max(atomicLoad(&radiance_cache[slot].sample_count), 1u);
            let inv = 1.0 / (f32(min(cnt, 256u)) * 1024.0);
            return vec3<f32>(
                f32(atomicLoad(&radiance_cache[slot].rad_r)) * inv,
                f32(atomicLoad(&radiance_cache[slot].rad_g)) * inv,
                f32(atomicLoad(&radiance_cache[slot].rad_b)) * inv,
            );
        }
    }
    return vec3<f32>(0.0);
}

fn update_reservoir(
    r: ptr<function, ReservoirGpu>,
    candidate: u32,
    weight: f32,
    target_pdf: f32,
    m_add: f32,
    seed: ptr<function, u32>,
) {
    (*r).w_sum += weight;
    (*r).m_count += m_add;
    if weight > 0.0 && rand01(seed) * (*r).w_sum < weight {
        (*r).sample_idx = candidate;
        (*r).target_pdf = target_pdf;
    }
}

fn cosine_hemisphere(n: vec3<f32>, u1: f32, u2: f32) -> vec3<f32> {
    let r = sqrt(max(u1, 0.0));
    let phi = 6.2831853 * u2;
    let x = r * cos(phi);
    let y = r * sin(phi);
    let z = sqrt(max(1.0 - u1, 0.0));
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.9);
    let t = normalize(cross(up, n));
    let b = cross(n, t);
    return normalize(t * x + b * y + n * z);
}

fn empty_gi_reservoir() -> GiReservoirGpu {
    return GiReservoirGpu(
        vec4<f32>(0.0, 0.0, 0.0, -1.0),
        vec4<f32>(0.0, 1.0, 0.0, 0.0),
        vec4<f32>(0.0, 0.0, 0.0, 0.0),
        vec4<f32>(0.0, 0.0, 0.0, 0.0),
    );
}

fn update_gi_reservoir(
    r: ptr<function, GiReservoirGpu>,
    hit_pos: vec3<f32>,
    hit_dist: f32,
    hit_normal: vec3<f32>,
    radiance: vec3<f32>,
    weight: f32,
    target_pdf: f32,
    m_add: f32,
    seed: ptr<function, u32>,
) {
    (*r).radiance_wsum.w += weight;
    (*r).hit_normal_m.w += m_add;
    if weight > 0.0 && rand01(seed) * (*r).radiance_wsum.w < weight {
        (*r).hit_pos_dist = vec4<f32>(hit_pos, hit_dist);
        (*r).hit_normal_m = vec4<f32>(hit_normal, (*r).hit_normal_m.w);
        (*r).radiance_wsum = vec4<f32>(radiance, (*r).radiance_wsum.w);
        (*r).wout_pdf_vis.y = target_pdf;
    }
}

@compute @workgroup_size(8, 8, 1)
fn cs_screen_initial_temporal(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = u.extent_counts.x;
    let h = u.extent_counts.y;
    if gid.x >= w || gid.y >= h {
        return;
    }
    let px = gid.y * w + gid.x;
    let gi_w = (w + 1u) >> 1u;
    let gi_px = (gid.y >> 1u) * gi_w + (gid.x >> 1u);
    let gi_owner = ((gid.x & 1u) == 0u) && ((gid.y & 1u) == 0u);
    let coord = vec2<i32>(i32(gid.x), i32(gid.y));
    let depth = textureLoad(scene_depth, coord, 0);
    if depth >= 0.9999 {
        curr_reservoirs[px] = ReservoirGpu(0u, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        if gi_owner {
            curr_gi_reservoirs[gi_px] = empty_gi_reservoir();
        }
        return;
    }
    let aux = textureLoad(scene_aux, coord, 0);
    let n = normalize(aux.xyz * 2.0 - 1.0);
    let roughness = max(aux.w, 0.06);
    let alb_met = textureLoad(scene_albedo, coord, 0);
    let albedo = alb_met.rgb;
    let metallic = alb_met.a;
    let world_pos = reconstruct_world(gid.x, gid.y, depth);

    let light_count = u.extent_counts.z;
    let m_cands = max(u.extent_counts.w, 1u);
    var seed = pcg_hash(px ^ (u32(u.camera_pos_time.w) * 1664525u + 1013904223u));
    var r = ReservoirGpu(0u, 0.0, 0.0, 0.0, 0.0, world_pos.x, world_pos.y, world_pos.z);

    if light_count > 0u {
        let inv_pdf = f32(light_count);
        for (var k = 0u; k < m_cands; k += 1u) {
            let li = min(u32(rand01(&seed) * f32(light_count)), light_count - 1u);
            let contrib = eval_screen_light(world_pos, n, roughness, albedo, metallic, li);
            let p_hat = luma(contrib);
            update_reservoir(&r, li, p_hat * inv_pdf, p_hat, 1.0, &seed);
        }
    }

    // Secondary HW RT cosine-weighted hemisphere bounce for Multi-Bounce ReSTIR Indirect GI.
    var gi_r = empty_gi_reservoir();
    let bounce_dir = cosine_hemisphere(n, rand01(&seed), rand01(&seed));
    let bounce_hit = restir_trace_bounce(world_pos + n * 0.02, bounce_dir);
    if bounce_hit.w > 0.0 {
        let hit_pos = bounce_hit.xyz;
        let hit_n = normalize(-bounce_dir);
        var bounce_rad = cache_query(hit_pos, hit_n);
        // 1-candidate direct light bounce check for immediate 1st-frame responsiveness.
        if light_count > 0u {
            let bli = min(u32(rand01(&seed) * f32(light_count)), light_count - 1u);
            let bl = lights[bli];
            let b_to_l = bl.position_radius.xyz - hit_pos;
            let b_d_sq = dot(b_to_l, b_to_l);
            let b_rad = max(bl.position_radius.w, 0.05);
            if b_d_sq < b_rad * b_rad && b_d_sq > 1.0e-5 {
                let b_d = sqrt(b_d_sq);
                let b_ldir = b_to_l / b_d;
                let b_ndl = max(dot(hit_n, b_ldir), 0.0);
                if b_ndl > 0.0 {
                    var b_emit = 1.0;
                    if bl.normal_area.w > 0.0 {
                        b_emit = max(dot(normalize(bl.normal_area.xyz), -b_ldir), 0.0);
                    }
                    if b_emit > 0.0 {
                        let b_vis = restir_visibility(hit_pos + hit_n * 0.02, b_ldir, b_d);
                        if b_vis > 0.0 {
                            let b_ratio = b_d / b_rad;
                            let b_r2 = b_ratio * b_ratio;
                            let b_win = max(1.0 - b_r2 * b_r2, 0.0);
                            let b_atten = (b_win * b_win) / (b_d_sq + 0.25) * b_emit;
                            let b_direct = bl.color_intensity.rgb * bl.color_intensity.w * b_atten * b_ndl * (0.65 / PI) * f32(light_count);
                            bounce_rad = max(bounce_rad, b_direct);
                        }
                    }
                }
            }
        }
        let p_hat_gi = luma(bounce_rad) * max(dot(n, bounce_dir), 0.0);
        update_gi_reservoir(&gi_r, hit_pos, bounce_hit.w, hit_n, bounce_rad, p_hat_gi * PI, p_hat_gi, 1.0, &seed);
    }

    // Reprojected temporal reservoir reuse (Direct DI + Indirect GI).
    if u.params.w > 0.5 && u.camera_pos_time.w > 0.5 && light_count > 0u {
        let prev_clip = u.prev_view_proj * vec4<f32>(world_pos, 1.0);
        if prev_clip.w > 1.0e-4 {
            let p_ndc = prev_clip.xy / prev_clip.w;
            let p_uv = vec2<f32>(p_ndc.x * 0.5 + 0.5, 0.5 - p_ndc.y * 0.5);
            if p_uv.x >= 0.0 && p_uv.x < 1.0 && p_uv.y >= 0.0 && p_uv.y < 1.0 {
                let pxi = u32(clamp(p_uv.x * f32(w), 0.0, f32(w - 1u)));
                let pyi = u32(clamp(p_uv.y * f32(h), 0.0, f32(h - 1u)));
                let prev_px = pyi * w + pxi;
                let prev = prev_reservoirs[prev_px];
                let prev_pos = vec3<f32>(prev.pos_x, prev.pos_y, prev.pos_z);
                let pos_match = length(prev_pos - world_pos) < 0.35;
                if pos_match && prev.m_count > 0.0 && prev.w_out > 0.0 && prev.sample_idx < light_count {
                    let m_clamped = min(prev.m_count, max(u.params.x, 1.0));
                    let p_hat_curr = luma(eval_screen_light(world_pos, n, roughness, albedo, metallic, prev.sample_idx));
                    update_reservoir(&r, prev.sample_idx, p_hat_curr * prev.w_out * m_clamped, p_hat_curr, m_clamped, &seed);
                }
                let prev_gi_px = (pyi >> 1u) * gi_w + (pxi >> 1u);
                let prev_gi = prev_gi_reservoirs[prev_gi_px];
                if gi_owner && pos_match && prev_gi.wout_pdf_vis.z > 0.5 && prev_gi.hit_normal_m.w > 0.0 && prev_gi.wout_pdf_vis.x > 0.0 && prev_gi.hit_pos_dist.w > 0.0 {
                    let gi_m_clamped = min(prev_gi.hit_normal_m.w, 16.0);
                    let to_prev = prev_gi.hit_pos_dist.xyz - world_pos;
                    let d_prev = length(to_prev);
                    if d_prev > 1.0e-3 {
                        let cos_prev = max(dot(to_prev / d_prev, n), 0.0);
                        let p_hat_prev = luma(prev_gi.radiance_wsum.rgb) * cos_prev;
                        let w_prev = p_hat_prev * prev_gi.wout_pdf_vis.x * gi_m_clamped;
                        update_gi_reservoir(
                            &gi_r,
                            prev_gi.hit_pos_dist.xyz,
                            d_prev,
                            prev_gi.hit_normal_m.xyz,
                            prev_gi.radiance_wsum.rgb,
                            w_prev,
                            p_hat_prev,
                            gi_m_clamped,
                            &seed,
                        );
                    }
                }
            }
        }
    }

    if r.target_pdf > 1.0e-6 && r.m_count > 0.0 {
        r.w_out = r.w_sum / (r.m_count * r.target_pdf);
    } else {
        r.w_out = 0.0;
    }
    curr_reservoirs[px] = r;

    if gi_owner {
        if gi_r.wout_pdf_vis.y > 1.0e-6 && gi_r.hit_normal_m.w > 0.0 {
            gi_r.wout_pdf_vis.x = min(gi_r.radiance_wsum.w / (gi_r.hit_normal_m.w * gi_r.wout_pdf_vis.y), 16.0);
        } else {
            gi_r.wout_pdf_vis.x = 0.0;
        }
        gi_r.wout_pdf_vis.z = 1.0;
        curr_gi_reservoirs[gi_px] = gi_r;
    }

    if r.w_out > 0.0 && light_count > 0u {
        let light = lights[r.sample_idx];
        let to_l = light.position_radius.xyz - world_pos;
        let dist = length(to_l);
        let vis = select(0.0, restir_visibility(world_pos + n * 0.02, to_l / max(dist, 1.0e-4), dist), dist > 1.0e-3);
        if vis > 0.0 {
            let direct_est = eval_screen_light(world_pos, n, roughness, albedo, metallic, r.sample_idx) * (r.w_out * vis);
            cache_inject(world_pos, n, direct_est);
        }
    }
    if gi_r.hit_pos_dist.w > 0.0 && gi_r.wout_pdf_vis.x > 0.0 {
        let bounce_est = albedo * (1.0 - metallic) * (gi_r.radiance_wsum.rgb * gi_r.wout_pdf_vis.x / PI) * 0.75;
        if luma(bounce_est) > 1.0e-4 {
            cache_inject(world_pos, n, bounce_est);
        }
    }
}

@compute @workgroup_size(8, 8, 1)
fn cs_screen_spatial_resolve(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = u.extent_counts.x;
    let h = u.extent_counts.y;
    if gid.x >= w || gid.y >= h {
        return;
    }
    let px = gid.y * w + gid.x;
    let gi_w = (w + 1u) >> 1u;
    let gi_px = (gid.y >> 1u) * gi_w + (gid.x >> 1u);
    let gi_owner = ((gid.x & 1u) == 0u) && ((gid.y & 1u) == 0u);
    let coord = vec2<i32>(i32(gid.x), i32(gid.y));
    let depth = textureLoad(scene_depth, coord, 0);
    if depth >= 0.9999 {
        if gi_owner {
            curr_gi_reservoirs[gi_px] = empty_gi_reservoir();
        }
        textureStore(out_tex, coord, vec4<f32>(0.0));
        return;
    }
    let aux = textureLoad(scene_aux, coord, 0);
    let n = normalize(aux.xyz * 2.0 - 1.0);
    let roughness = max(aux.w, 0.06);
    let alb_met = textureLoad(scene_albedo, coord, 0);
    let albedo = alb_met.rgb;
    let metallic = alb_met.a;
    let world_pos = reconstruct_world(gid.x, gid.y, depth);
    let light_count = u.extent_counts.z;
    var seed = pcg_hash((px ^ 0xA511E9B3u) + u32(u.camera_pos_time.w) * 2654435761u);

    let center_r = prev_reservoirs[px];
    var combined = ReservoirGpu(0u, 0.0, 0.0, 0.0, 0.0, world_pos.x, world_pos.y, world_pos.z);
    let center_gi = prev_gi_reservoirs[gi_px];
    var gi_combined = empty_gi_reservoir();
    let radius = max(u.params.y, 1.0);
    let m_c = max(center_r.m_count, 0.0);
    var c_mis_sum = 0.0;
    var valid_neighbors = 0.0;

    if u.params.w > 0.5 && light_count > 0u && (m_c > 0.0 || center_gi.hit_normal_m.w > 0.0) {
        let offsets = array<vec2<f32>, 4>(
            vec2<f32>( 1.0,  0.3),
            vec2<f32>(-1.0, -0.3),
            vec2<f32>(-0.3,  1.0),
            vec2<f32>( 0.3, -1.0),
        );
        let rot = rand01(&seed) * 6.2831853;
        let cr = cos(rot);
        let sr = sin(rot);
        for (var k = 0u; k < 4u; k += 1u) {
            let o = offsets[k];
            let ro = vec2<f32>(o.x * cr - o.y * sr, o.x * sr + o.y * cr) * radius;
            let nx = clamp(i32(gid.x) + i32(round(ro.x)), 0, i32(w) - 1);
            let ny = clamp(i32(gid.y) + i32(round(ro.y)), 0, i32(h) - 1);
            let npx = u32(ny) * w + u32(nx);
            if npx == px {
                continue;
            }
            let ncoord = vec2<i32>(nx, ny);
            let nd = textureLoad(scene_depth, ncoord, 0);
            if nd >= 0.9999 || abs(nd - depth) > 0.02 {
                continue;
            }
            let n_aux = textureLoad(scene_aux, ncoord, 0);
            let n_norm = normalize(n_aux.xyz * 2.0 - 1.0);
            if dot(n, n_norm) < 0.85 {
                continue;
            }

            // Spatial GI reservoir reuse with clamped Jacobian solid-angle determinant.
            let n_gi_px = (u32(ny) >> 1u) * gi_w + (u32(nx) >> 1u);
            let n_gi = prev_gi_reservoirs[n_gi_px];
            if n_gi.hit_normal_m.w > 0.0 && n_gi.wout_pdf_vis.x > 0.0 && n_gi.hit_pos_dist.w > 0.0 {
                let to_q = n_gi.hit_pos_dist.xyz - world_pos;
                let d_q_sq = max(dot(to_q, to_q), 0.04);
                let d_q = sqrt(d_q_sq);
                let dir_q = to_q / d_q;
                let cos_q = max(dot(dir_q, n), 0.0);
                if cos_q > 1.0e-4 {
                    let cos_hit_q = max(dot(-dir_q, n_gi.hit_normal_m.xyz), 0.05);
                    let d_r_sq = max(n_gi.hit_pos_dist.w * n_gi.hit_pos_dist.w, 0.04);
                    let jacobian = clamp((cos_hit_q * d_r_sq) / max(d_q_sq, 0.04), 0.15, 4.0);
                    let p_hat_q = luma(n_gi.radiance_wsum.rgb) * cos_q;
                    let m_gi_n = min(n_gi.hit_normal_m.w, 16.0);
                    let w_gi_n = p_hat_q * jacobian * n_gi.wout_pdf_vis.x * m_gi_n;
                    update_gi_reservoir(
                        &gi_combined,
                        n_gi.hit_pos_dist.xyz,
                        d_q,
                        n_gi.hit_normal_m.xyz,
                        n_gi.radiance_wsum.rgb,
                        w_gi_n,
                        p_hat_q,
                        m_gi_n,
                        &seed,
                    );
                }
            }

            let nr = prev_reservoirs[npx];
            if m_c <= 0.0 || nr.m_count <= 0.0 || nr.sample_idx >= light_count {
                continue;
            }
            let n_world = reconstruct_world(u32(nx), u32(ny), nd);
            let n_rough = max(n_aux.w, 0.06);
            let n_alb_met = textureLoad(scene_albedo, ncoord, 0);
            let m_n = min(nr.m_count, max(u.params.x, 1.0));
            valid_neighbors += 1.0;

            if center_r.w_out > 0.0 && center_r.target_pdf > 1.0e-6 {
                let p_n_at_c = luma(eval_screen_light(n_world, n_norm, n_rough, n_alb_met.rgb, n_alb_met.a, center_r.sample_idx));
                let denom_c = m_c * center_r.target_pdf + m_n * p_n_at_c;
                if denom_c > 1.0e-8 {
                    c_mis_sum += (m_c * center_r.target_pdf) / denom_c;
                }
            }
            if nr.w_out > 0.0 {
                let p_c_at_n = luma(eval_screen_light(world_pos, n, roughness, albedo, metallic, nr.sample_idx));
                if p_c_at_n > 1.0e-6 {
                    let denom_n = m_n * nr.target_pdf + m_c * p_c_at_n;
                    if denom_n > 1.0e-8 {
                        let mis_n = (m_n * nr.target_pdf) / denom_n;
                        update_reservoir(&combined, nr.sample_idx, mis_n * p_c_at_n * nr.w_out, p_c_at_n, m_n, &seed);
                    }
                }
            }
        }
    }

    if center_r.m_count > 0.0 && center_r.w_out > 0.0 && center_r.target_pdf > 1.0e-6 {
        let w_c = select(
            center_r.target_pdf * center_r.w_out,
            (1.0 + c_mis_sum) * center_r.target_pdf * center_r.w_out,
            valid_neighbors > 0.0,
        );
        update_reservoir(&combined, center_r.sample_idx, w_c, center_r.target_pdf, center_r.m_count, &seed);
    }

    let inv_k = 1.0 / (1.0 + valid_neighbors);
    if combined.target_pdf > 1.0e-6 && combined.m_count > 0.0 {
        combined.w_out = (combined.w_sum * inv_k) / combined.target_pdf;
    } else {
        combined.w_out = 0.0;
    }
    curr_reservoirs[px] = combined;

    if center_gi.hit_normal_m.w > 0.0 && center_gi.wout_pdf_vis.x > 0.0 && center_gi.hit_pos_dist.w > 0.0 {
        let m_gi_c = min(center_gi.hit_normal_m.w, 16.0);
        let w_gi_c = center_gi.wout_pdf_vis.y * center_gi.wout_pdf_vis.x * m_gi_c;
        update_gi_reservoir(
            &gi_combined,
            center_gi.hit_pos_dist.xyz,
            center_gi.hit_pos_dist.w,
            center_gi.hit_normal_m.xyz,
            center_gi.radiance_wsum.rgb,
            w_gi_c,
            center_gi.wout_pdf_vis.y,
            m_gi_c,
            &seed,
        );
    }
    if gi_combined.wout_pdf_vis.y > 1.0e-6 && gi_combined.hit_normal_m.w > 0.0 {
        gi_combined.wout_pdf_vis.x = min(
            gi_combined.radiance_wsum.w / (gi_combined.hit_normal_m.w * gi_combined.wout_pdf_vis.y),
            16.0,
        );
    } else {
        gi_combined.wout_pdf_vis.x = 0.0;
    }
    gi_combined.wout_pdf_vis.z = 1.0;
    if gi_owner {
        curr_gi_reservoirs[gi_px] = gi_combined;
    }

    var direct = vec3<f32>(0.0);
    if combined.w_out > 0.0 && light_count > 0u {
        let light = lights[combined.sample_idx];
        let to_l = light.position_radius.xyz - world_pos;
        let dist = length(to_l);
        if dist > 1.0e-3 {
            let vis = restir_visibility(world_pos + n * 0.02, to_l / dist, dist);
            if vis > 0.0 {
                direct = eval_screen_light(world_pos, n, roughness, albedo, metallic, combined.sample_idx) * (combined.w_out * vis);
            }
        }
    }
    // Multi-bounce indirect GI: Full ReSTIR Indirect GI (secondary HW RT bounce + Jacobian resampling)
    // with stochastic tangent-plane 4-cascade World Radiance Cache fallback when no secondary hit occurred.
    let cam_dist = length(world_pos - u.camera_pos_time.xyz);
    var cell_sz = 0.25;
    if cam_dist > 48.0 {
        cell_sz = 16.0;
    } else if cam_dist > 16.0 {
        cell_sz = 4.0;
    } else if cam_dist > 4.0 {
        cell_sz = 1.0;
    }
    let j_axis = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.9);
    let j_t = normalize(cross(j_axis, n));
    let j_b = cross(n, j_t);
    let jitter_pos = world_pos + (j_t * (rand01(&seed) - 0.5) + j_b * (rand01(&seed) - 0.5)) * (cell_sz * 0.95);
    let cache_irrad = cache_query(jitter_pos, n);
    var indirect_gi = vec3<f32>(0.0);
    if gi_combined.hit_pos_dist.w > 0.0 && gi_combined.wout_pdf_vis.x > 0.0 {
        let gi_rad = gi_combined.radiance_wsum.rgb * gi_combined.wout_pdf_vis.x;
        indirect_gi = albedo * (1.0 - metallic) * (gi_rad / PI);
    } else {
        indirect_gi = albedo * (1.0 - metallic) * cache_irrad * 0.35;
    }
    let total = min(direct + indirect_gi, vec3<f32>(24.0));
    textureStore(out_tex, coord, vec4<f32>(total, 0.0));
}
"#;

const RESTIR_COMPOSITE_WGSL: &str = r#"
@group(0) @binding(0) var restir_tex: texture_2d<f32>;
@group(0) @binding(1) var scene_depth: texture_depth_2d;
@group(0) @binding(2) var scene_aux: texture_2d<f32>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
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
    return out;
}

// Fast 5x5 stride-2 edge-preserving depth + normal bilateral filter for clean ReSTIR DI/GI.
fn filtered_restir(clip_xy: vec2<f32>) -> vec3<f32> {
    let dims = vec2<i32>(textureDimensions(restir_tex));
    let max_c = max(dims - vec2<i32>(1), vec2<i32>(0));
    let c = clamp(vec2<i32>(clip_xy), vec2<i32>(0), max_c);
    let d0 = textureLoad(scene_depth, c, 0);
    if d0 >= 0.9999 {
        return vec3<f32>(0.0);
    }
    let n0 = normalize(textureLoad(scene_aux, c, 0).xyz * 2.0 - 1.0);
    let r0 = textureLoad(restir_tex, c, 0).rgb;

    var sum = r0 * 4.0;
    var w_sum = 4.0;
    let offs = array<vec2<i32>, 12>(
        vec2<i32>( 1,  0), vec2<i32>(-1,  0), vec2<i32>( 0,  1), vec2<i32>( 0, -1),
        vec2<i32>( 2,  2), vec2<i32>(-2,  2), vec2<i32>( 2, -2), vec2<i32>(-2, -2),
        vec2<i32>( 3,  0), vec2<i32>(-3,  0), vec2<i32>( 0,  3), vec2<i32>( 0, -3),
    );
    let spatial_w = array<f32, 12>(
        2.0, 2.0, 2.0, 2.0,
        1.2, 1.2, 1.2, 1.2,
        0.7, 0.7, 0.7, 0.7,
    );
    for (var i = 0; i < 12; i += 1) {
        let sc = clamp(c + offs[i], vec2<i32>(0), max_c);
        let sd = textureLoad(scene_depth, sc, 0);
        if sd >= 0.9999 {
            continue;
        }
        let dz = abs(sd - d0);
        let w_d = exp(-dz * 380.0);
        let sn = normalize(textureLoad(scene_aux, sc, 0).xyz * 2.0 - 1.0);
        let dn = max(dot(n0, sn), 0.0);
        let w_n = dn * dn * dn * dn;
        let w = spatial_w[i] * w_d * w_n;
        sum += textureLoad(restir_tex, sc, 0).rgb * w;
        w_sum += w;
    }
    return sum / max(w_sum, 1.0e-4);
}

@fragment
fn fs_hdr(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(filtered_restir(in.clip.xy), 0.0);
}

@fragment
fn fs_srgb(in: VsOut) -> @location(0) vec4<f32> {
    let hdr = filtered_restir(in.clip.xy);
    let mapped = clamp((hdr * (2.51 * hdr + 0.03)) / (hdr * (2.43 * hdr + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(mapped, 0.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RestirScreenUniformsGpu {
    inv_view_proj: [[f32; 4]; 4],
    prev_view_proj: [[f32; 4]; 4],
    camera_pos_time: [f32; 4],
    extent_counts: [u32; 4],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct DynamicLightGpu {
    /// xyz = world position, w = attenuation radius.
    pub position_radius: [f32; 4],
    /// rgb = linear light color, w = intensity.
    pub color_intensity: [f32; 4],
    /// xyz = emitter normal (for emissive mesh triangles), w = area (>0 enables cosine emission).
    pub normal_area: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct SurfaceSampleGpu {
    /// xyz = world position, w = linear depth (<= 0 = sky/empty).
    pub pos_depth: [f32; 4],
    /// xyz = unit world normal, w = roughness.
    pub normal_roughness: [f32; 4],
    /// rgb = linear albedo, w = metallic.
    pub albedo_metallic: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct ReservoirGpu {
    sample_idx: u32,
    m_count: f32,
    w_sum: f32,
    w_out: f32,
    target_pdf: f32,
    pos_x: f32,
    pos_y: f32,
    pos_z: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct GiReservoirGpu {
    /// xyz = secondary hit world pos, w = hit distance (> 0 if valid hit).
    hit_pos_dist: [f32; 4],
    /// xyz = secondary hit normal, w = m_count.
    hit_normal_m: [f32; 4],
    /// rgb = incoming radiance at secondary hit, w = w_sum.
    radiance_wsum: [f32; 4],
    /// x = w_out, y = target_pdf, z = primary world pos hash/validity, w = reserved.
    wout_pdf_vis: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RestirUniformsGpu {
    camera_pos_time: [f32; 4],
    extent_counts: [u32; 4],
    params: [f32; 4],
    sun_dir_intensity: [f32; 4],
}

/// GPU-executed ReSTIR DI/GI + World Radiance Cache compute engine.
pub struct RestirGiEngine {
    decay_pipe: wgpu::ComputePipeline,
    init_temporal_pipe: wgpu::ComputePipeline,
    spatial_resolve_pipe: wgpu::ComputePipeline,
    uniform_buf: wgpu::Buffer,
    lights_buf: wgpu::Buffer,
    surfaces_buf: wgpu::Buffer,
    reservoir_a: wgpu::Buffer,
    reservoir_b: wgpu::Buffer,
    radiance_cache_buf: wgpu::Buffer,
    out_radiance_buf: wgpu::Buffer,
    readback_buf: wgpu::Buffer,
    bg_a_to_b: wgpu::BindGroup,
    bg_b_to_a: wgpu::BindGroup,
    width: u32,
    height: u32,
    light_count: u32,
    frame_index: u32,
}

pub type RestirRadianceReadback = (Vec<[f32; 4]>, Vec<[f32; 4]>);

impl RestirGiEngine {
    pub fn new(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        lights: &[DynamicLightGpu],
        surfaces: &[SurfaceSampleGpu],
    ) -> Result<Self, RenderError> {
        let w = width.max(1);
        let h = height.max(1);
        let pixels = (w as usize) * (h as usize);
        if surfaces.len() != pixels {
            return Err(RenderError::Geometry("surfaces slice must equal width * height"));
        }
        let light_count = lights.len().min(MAX_DYNAMIC_LIGHTS);
        let mut light_vec = Vec::with_capacity(light_count.max(1));
        if light_count == 0 {
            light_vec.push(DynamicLightGpu {
                position_radius: [0.0; 4],
                color_intensity: [0.0; 4],
                normal_area: [0.0; 4],
            });
        } else {
            light_vec.extend_from_slice(&lights[..light_count]);
        }

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-restir-u"),
            size: std::mem::size_of::<RestirUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lights_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-restir-lights"),
            contents: cast_slice(&light_vec),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let surfaces_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-restir-surfaces"),
            contents: cast_slice(surfaces),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let res_bytes = (pixels * std::mem::size_of::<ReservoirGpu>()) as u64;
        let reservoir_a = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-restir-res-a"),
            size: res_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let reservoir_b = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-restir-res-b"),
            size: res_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // 8 u32s = 32 bytes per radiance cache cell.
        let radiance_cache_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-radiance-cache"),
            size: (RADIANCE_CACHE_CELLS * 32) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let out_bytes = (pixels * 2 * 16) as u64;
        let out_radiance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-restir-out"),
            size: out_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-restir-rb"),
            size: out_bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-restir-wgsl"),
            source: wgpu::ShaderSource::Wgsl(RESTIR_WGSL.into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-restir-bgl"),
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
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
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
        let make_bg = |prev: &wgpu::Buffer, curr: &wgpu::Buffer, label: &str| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: lights_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: surfaces_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: prev.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: curr.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: radiance_cache_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: out_radiance_buf.as_entire_binding() },
                ],
            })
        };
        let bg_a_to_b = make_bg(&reservoir_a, &reservoir_b, "aether-restir-a2b");
        let bg_b_to_a = make_bg(&reservoir_b, &reservoir_a, "aether-restir-b2a");

        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-restir-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let decay_pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-restir-cache-decay"),
            layout: Some(&pl),
            module: &shader,
            entry_point: Some("cs_cache_decay"),
            compilation_options: Default::default(),
            cache: None,
        });
        let init_temporal_pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-restir-init-temporal"),
            layout: Some(&pl),
            module: &shader,
            entry_point: Some("cs_restir_initial_temporal"),
            compilation_options: Default::default(),
            cache: None,
        });
        let spatial_resolve_pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-restir-spatial-resolve"),
            layout: Some(&pl),
            module: &shader,
            entry_point: Some("cs_restir_spatial_resolve"),
            compilation_options: Default::default(),
            cache: None,
        });

        Ok(Self {
            decay_pipe,
            init_temporal_pipe,
            spatial_resolve_pipe,
            uniform_buf,
            lights_buf,
            surfaces_buf,
            reservoir_a,
            reservoir_b,
            radiance_cache_buf,
            out_radiance_buf,
            readback_buf,
            bg_a_to_b,
            bg_b_to_a,
            width: w,
            height: h,
            light_count: light_count as u32,
            frame_index: 0,
        })
    }

    pub fn update_lights(&mut self, queue: &wgpu::Queue, lights: &[DynamicLightGpu]) {
        let count = lights.len().min(MAX_DYNAMIC_LIGHTS);
        if count > 0 {
            queue.write_buffer(&self.lights_buf, 0, cast_slice(&lights[..count]));
        }
        self.light_count = count as u32;
    }

    pub fn reset_history(&mut self) {
        self.frame_index = 0;
    }

    /// Execute one GPU ReSTIR DI/GI + World Radiance Cache frame (Pass 1 Temporal + Pass 2 Spatial).
    pub fn step(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera_pos: [f32; 3],
        candidates: u32,
        enable_reuse: bool,
    ) {
        let m_cands = candidates.max(1);
        let u = RestirUniformsGpu {
            camera_pos_time: [camera_pos[0], camera_pos[1], camera_pos[2], self.frame_index as f32],
            extent_counts: [self.width, self.height, self.light_count, m_cands],
            params: [20.0 * m_cands as f32, 6.0, 0.12, if enable_reuse { 1.0 } else { 0.0 }],
            sun_dir_intensity: [0.4, 0.85, 0.35, 0.0],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&u));

        let wg_x = self.width.div_ceil(8);
        let wg_y = self.height.div_ceil(8);
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-restir-enc"),
        });
        {
            // Pass 0: Exponential decay of 262,144-cell World Radiance Cache (224/256 per frame).
            let mut c0 = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-restir-cache-decay"),
                timestamp_writes: None,
            });
            c0.set_pipeline(&self.decay_pipe);
            c0.set_bind_group(0, &self.bg_a_to_b, &[]);
            c0.dispatch_workgroups((RADIANCE_CACHE_CELLS as u32) / 256, 1, 1);
        }
        {
            // Pass 1: prev=A -> curr=B (Initial RIS + Temporal Reuse + Radiance Cache Injection)
            let mut c1 = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-restir-pass1"),
                timestamp_writes: None,
            });
            c1.set_pipeline(&self.init_temporal_pipe);
            c1.set_bind_group(0, &self.bg_a_to_b, &[]);
            c1.dispatch_workgroups(wg_x, wg_y, 1);
        }
        {
            // Pass 2: prev=B -> curr=A (4-Neighbor Spatial Reuse + Radiance Cache Multi-Bounce GI Resolve)
            let mut c2 = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-restir-pass2"),
                timestamp_writes: None,
            });
            c2.set_pipeline(&self.spatial_resolve_pipe);
            c2.set_bind_group(0, &self.bg_b_to_a, &[]);
            c2.dispatch_workgroups(wg_x, wg_y, 1);
        }
        queue.submit(Some(enc.finish()));
        self.frame_index = self.frame_index.wrapping_add(1);
    }

    /// Read back `(direct_restir_di, world_radiance_cache_gi)` buffers (`[r, g, b, meta]` per pixel).
    pub fn readback_radiance(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<RestirRadianceReadback, RenderError> {
        let pixels = (self.width as usize) * (self.height as usize);
        let bytes = (pixels * 2 * 16) as u64;
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.out_radiance_buf, 0, &self.readback_buf, 0, bytes);
        queue.submit(Some(enc.finish()));

        let slice = self.readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?
            .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
        let all: &[[f32; 4]] = cast_slice(&mapped);
        let direct = all[..pixels].to_vec();
        let gi = all[pixels..pixels * 2].to_vec();
        drop(mapped);
        self.readback_buf.unmap();
        Ok((direct, gi))
    }

    pub fn _keep_alive(&self) -> (&wgpu::Buffer, &wgpu::Buffer, &wgpu::Buffer, &wgpu::Buffer) {
        (&self.surfaces_buf, &self.reservoir_a, &self.reservoir_b, &self.radiance_cache_buf)
    }
}

/// Screen-space ReSTIR DI/GI + 4-Cascade World Radiance Cache pass integrated directly into
/// `Renderer::draw_timed` with optional Hardware RT `ray_query` visibility rays and additive
/// HDR/sRGB compositing into `Renderer`'s PBR/TAA pipeline.
pub(crate) struct RestirScreenPass {
    decay_pipe: wgpu::ComputePipeline,
    init_pipe: wgpu::ComputePipeline,
    spatial_pipe: wgpu::ComputePipeline,
    composite_hdr_pipe: wgpu::RenderPipeline,
    composite_srgb_pipe: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    rt_bgl: Option<wgpu::BindGroupLayout>,
    rt_bg: Option<wgpu::BindGroup>,
    rt_tlas_gen: u64,
    composite_bgl: wgpu::BindGroupLayout,
    uniform_buf: wgpu::Buffer,
    lights_buf: wgpu::Buffer,
    reservoir_a: wgpu::Buffer,
    reservoir_b: wgpu::Buffer,
    gi_reservoirs_a: wgpu::Buffer,
    gi_reservoirs_b: wgpu::Buffer,
    radiance_cache_buf: wgpu::Buffer,
    _out_tex: wgpu::Texture,
    out_view: wgpu::TextureView,
    bg_a_to_b: wgpu::BindGroup,
    bg_b_to_a: wgpu::BindGroup,
    composite_bg: wgpu::BindGroup,
    width: u32,
    height: u32,
    light_count: u32,
    frame_index: u32,
    prev_vp: Option<Mat4>,
}

impl RestirScreenPass {
    pub fn new(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        depth_view: &wgpu::TextureView,
        aux_view: &wgpu::TextureView,
        albedo_view: &wgpu::TextureView,
        enable_hw_rt: bool,
    ) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let pixels = (w as usize) * (h as usize);

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-restir-scr-u"),
            size: std::mem::size_of::<RestirScreenUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lights_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-restir-scr-lights"),
            size: (MAX_DYNAMIC_LIGHTS * std::mem::size_of::<DynamicLightGpu>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let res_bytes = (pixels.max(1) * std::mem::size_of::<ReservoirGpu>()) as u64;
        let reservoir_a = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-restir-scr-res-a"),
            size: res_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let reservoir_b = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-restir-scr-res-b"),
            size: res_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let gi_pixels = (w.div_ceil(2) as usize) * (h.div_ceil(2) as usize);
        let gi_res_bytes = (gi_pixels.max(1) * std::mem::size_of::<GiReservoirGpu>()) as u64;
        let gi_reservoirs_a = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-restir-scr-gi-res-a"),
            size: gi_res_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let gi_reservoirs_b = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-restir-scr-gi-res-b"),
            size: gi_res_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let radiance_cache_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-restir-scr-cache"),
            size: (RADIANCE_CACHE_CELLS * 32) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let out_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-restir-scr-out"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let out_view = out_tex.create_view(&Default::default());

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-restir-scr-bgl"),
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
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: HDR_FORMAT,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 9,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 10,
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

        let rt_bgl = enable_hw_rt.then(|| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("aether-restir-scr-rt-bgl"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::AccelerationStructure {
                        vertex_return: false,
                    },
                    count: None,
                }],
            })
        });

        let mut src = String::with_capacity(RESTIR_VIS_RT.len() + RESTIR_SCREEN_BODY.len() + 64);
        if enable_hw_rt {
            src.push_str("enable wgpu_ray_query;\n");
            src.push_str(RESTIR_VIS_RT);
        } else {
            src.push_str(RESTIR_VIS_STUB);
        }
        src.push_str(RESTIR_SCREEN_BODY);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-restir-scr-wgsl"),
            source: wgpu::ShaderSource::Wgsl(src.into()),
        });

        let layouts: Vec<Option<&wgpu::BindGroupLayout>> = if let Some(ref rb) = rt_bgl {
            vec![Some(&bgl), Some(rb)]
        } else {
            vec![Some(&bgl)]
        };
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-restir-scr-pl"),
            bind_group_layouts: &layouts,
            immediate_size: 0,
        });
        let decay_pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-restir-scr-decay"),
            layout: Some(&pl),
            module: &shader,
            entry_point: Some("cs_cache_decay"),
            compilation_options: Default::default(),
            cache: None,
        });
        let init_pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-restir-scr-init"),
            layout: Some(&pl),
            module: &shader,
            entry_point: Some("cs_screen_initial_temporal"),
            compilation_options: Default::default(),
            cache: None,
        });
        let spatial_pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-restir-scr-spatial"),
            layout: Some(&pl),
            module: &shader,
            entry_point: Some("cs_screen_spatial_resolve"),
            compilation_options: Default::default(),
            cache: None,
        });

        let (bg_a_to_b, bg_b_to_a) = Self::make_bgs(
            device,
            &bgl,
            &uniform_buf,
            &lights_buf,
            depth_view,
            aux_view,
            albedo_view,
            &reservoir_a,
            &reservoir_b,
            &gi_reservoirs_a,
            &gi_reservoirs_b,
            &radiance_cache_buf,
            &out_view,
        );

        let comp_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-restir-comp-wgsl"),
            source: wgpu::ShaderSource::Wgsl(RESTIR_COMPOSITE_WGSL.into()),
        });
        let composite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-restir-comp-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let comp_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-restir-comp-pl"),
            bind_group_layouts: &[Some(&composite_bgl)],
            immediate_size: 0,
        });
        let additive_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };
        let make_comp_pipe = |label: &str, entry: &str, format: wgpu::TextureFormat| {
            device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&comp_pl),
                vertex: wgpu::VertexState {
                    module: &comp_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &comp_shader,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(additive_blend),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let composite_hdr_pipe = make_comp_pipe("aether-restir-comp-hdr", "fs_hdr", HDR_FORMAT);
        let composite_srgb_pipe = make_comp_pipe(
            "aether-restir-comp-srgb",
            "fs_srgb",
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let composite_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-restir-comp-bg"),
            layout: &composite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&out_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(aux_view),
                },
            ],
        });

        Self {
            decay_pipe,
            init_pipe,
            spatial_pipe,
            composite_hdr_pipe,
            composite_srgb_pipe,
            bgl,
            rt_bgl,
            rt_bg: None,
            rt_tlas_gen: 0,
            composite_bgl,
            uniform_buf,
            lights_buf,
            reservoir_a,
            reservoir_b,
            gi_reservoirs_a,
            gi_reservoirs_b,
            radiance_cache_buf,
            _out_tex: out_tex,
            out_view,
            bg_a_to_b,
            bg_b_to_a,
            composite_bg,
            width: w,
            height: h,
            light_count: 0,
            frame_index: 0,
            prev_vp: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_bgs(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        uniform_buf: &wgpu::Buffer,
        lights_buf: &wgpu::Buffer,
        depth_view: &wgpu::TextureView,
        aux_view: &wgpu::TextureView,
        albedo_view: &wgpu::TextureView,
        res_a: &wgpu::Buffer,
        res_b: &wgpu::Buffer,
        gi_a: &wgpu::Buffer,
        gi_b: &wgpu::Buffer,
        cache_buf: &wgpu::Buffer,
        out_view: &wgpu::TextureView,
    ) -> (wgpu::BindGroup, wgpu::BindGroup) {
        let make = |prev: &wgpu::Buffer,
                    curr: &wgpu::Buffer,
                    prev_gi: &wgpu::Buffer,
                    curr_gi: &wgpu::Buffer,
                    label: &str| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: lights_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(depth_view) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(aux_view) },
                    wgpu::BindGroupEntry { binding: 4, resource: prev.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: curr.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: cache_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(out_view) },
                    wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(albedo_view) },
                    wgpu::BindGroupEntry { binding: 9, resource: prev_gi.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 10, resource: curr_gi.as_entire_binding() },
                ],
            })
        };
        (
            make(res_a, res_b, gi_a, gi_b, "aether-restir-scr-a2b"),
            make(res_b, res_a, gi_b, gi_a, "aether-restir-scr-b2a"),
        )
    }

    pub fn rebind_targets(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        depth_view: &wgpu::TextureView,
        aux_view: &wgpu::TextureView,
        albedo_view: &wgpu::TextureView,
    ) {
        let w = width.max(1);
        let h = height.max(1);
        if w != self.width || h != self.height {
            let pixels = (w as usize) * (h as usize);
            let res_bytes = (pixels.max(1) * std::mem::size_of::<ReservoirGpu>()) as u64;
            self.reservoir_a = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-restir-scr-res-a"),
                size: res_bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.reservoir_b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-restir-scr-res-b"),
                size: res_bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let gi_pixels = (w.div_ceil(2) as usize) * (h.div_ceil(2) as usize);
        let gi_res_bytes = (gi_pixels.max(1) * std::mem::size_of::<GiReservoirGpu>()) as u64;
            self.gi_reservoirs_a = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-restir-scr-gi-res-a"),
                size: gi_res_bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.gi_reservoirs_b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-restir-scr-gi-res-b"),
                size: gi_res_bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let out_tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("aether-restir-scr-out"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            self.out_view = out_tex.create_view(&Default::default());
            self._out_tex = out_tex;
            self.width = w;
            self.height = h;
        }
        self.composite_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-restir-comp-bg"),
            layout: &self.composite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.out_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(aux_view),
                },
            ],
        });
        let (a2b, b2a) = Self::make_bgs(
            device,
            &self.bgl,
            &self.uniform_buf,
            &self.lights_buf,
            depth_view,
            aux_view,
            albedo_view,
            &self.reservoir_a,
            &self.reservoir_b,
            &self.gi_reservoirs_a,
            &self.gi_reservoirs_b,
            &self.radiance_cache_buf,
            &self.out_view,
        );
        self.bg_a_to_b = a2b;
        self.bg_b_to_a = b2a;
        self.reset();
    }

    pub fn update_lights(&mut self, queue: &wgpu::Queue, lights: &[DynamicLightGpu]) {
        let count = lights.len().min(MAX_DYNAMIC_LIGHTS);
        if count > 0 {
            queue.write_buffer(&self.lights_buf, 0, cast_slice(&lights[..count]));
        }
        self.light_count = count as u32;
    }

    pub fn reset(&mut self) {
        self.frame_index = 0;
        self.prev_vp = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_and_composite(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        vp: Mat4,
        inv_vp: Mat4,
        camera_pos: [f32; 3],
        candidates: u32,
        tlas: Option<(&wgpu::Tlas, u64)>,
        hdr_target: Option<&wgpu::TextureView>,
        srgb_target: Option<&wgpu::TextureView>,
    ) {
        if self.light_count == 0 {
            return;
        }
        if let (Some(rt_bgl), Some((tlas_ref, gen))) = (&self.rt_bgl, tlas) {
            if self.rt_bg.is_none() || self.rt_tlas_gen != gen {
                self.rt_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("aether-restir-scr-rt-bg"),
                    layout: rt_bgl,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: tlas_ref.as_binding(),
                    }],
                }));
                self.rt_tlas_gen = gen;
            }
        }
        if self.rt_bgl.is_some() && self.rt_bg.is_none() {
            return;
        }

        let m_cands = candidates.clamp(1, 32);
        let prev = self.prev_vp.unwrap_or(vp);
        let u = RestirScreenUniformsGpu {
            inv_view_proj: inv_vp.to_cols_array_2d(),
            prev_view_proj: prev.to_cols_array_2d(),
            camera_pos_time: [
                camera_pos[0],
                camera_pos[1],
                camera_pos[2],
                self.frame_index as f32,
            ],
            extent_counts: [self.width, self.height, self.light_count, m_cands],
            params: [20.0 * m_cands as f32, 6.0, 0.12, 1.0],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&u));

        let wg_x = self.width.div_ceil(8);
        let wg_y = self.height.div_ceil(8);
        {
            let mut c0 = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-restir-scr-decay"),
                timestamp_writes: None,
            });
            c0.set_pipeline(&self.decay_pipe);
            c0.set_bind_group(0, &self.bg_a_to_b, &[]);
            if let Some(ref rt_bg) = self.rt_bg {
                c0.set_bind_group(1, rt_bg, &[]);
            }
            c0.dispatch_workgroups((RADIANCE_CACHE_CELLS as u32) / 256, 1, 1);
        }
        {
            let mut c1 = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-restir-scr-pass1"),
                timestamp_writes: None,
            });
            c1.set_pipeline(&self.init_pipe);
            c1.set_bind_group(0, &self.bg_a_to_b, &[]);
            if let Some(ref rt_bg) = self.rt_bg {
                c1.set_bind_group(1, rt_bg, &[]);
            }
            c1.dispatch_workgroups(wg_x, wg_y, 1);
        }
        {
            let mut c2 = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-restir-scr-pass2"),
                timestamp_writes: None,
            });
            c2.set_pipeline(&self.spatial_pipe);
            c2.set_bind_group(0, &self.bg_b_to_a, &[]);
            if let Some(ref rt_bg) = self.rt_bg {
                c2.set_bind_group(1, rt_bg, &[]);
            }
            c2.dispatch_workgroups(wg_x, wg_y, 1);
        }

        if let Some(hdr_view) = hdr_target {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-restir-comp-hdr"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: hdr_view,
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
            rpass.set_pipeline(&self.composite_hdr_pipe);
            rpass.set_bind_group(0, &self.composite_bg, &[]);
            rpass.draw(0..3, 0..1);
        }
        if let Some(srgb_view) = srgb_target {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-restir-comp-srgb"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: srgb_view,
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
            rpass.set_pipeline(&self.composite_srgb_pipe);
            rpass.set_bind_group(0, &self.composite_bg, &[]);
            rpass.draw(0..3, 0..1);
        }

        self.prev_vp = Some(vp);
        self.frame_index = self.frame_index.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    fn cpu_exact_direct(s: &SurfaceSampleGpu, cam: Vec3, lights: &[DynamicLightGpu]) -> [f32; 3] {
        let mut sum = [0.0f32; 3];
        let p = Vec3::new(s.pos_depth[0], s.pos_depth[1], s.pos_depth[2]);
        let n = Vec3::new(s.normal_roughness[0], s.normal_roughness[1], s.normal_roughness[2]).normalize();
        let v = (cam - p).normalize();
        let rough = s.normal_roughness[3].max(0.06);
        let a = rough * rough;
        let a2 = a * a;
        let alb = Vec3::new(s.albedo_metallic[0], s.albedo_metallic[1], s.albedo_metallic[2]);
        let met = s.albedo_metallic[3];
        let f0 = Vec3::splat(0.04).lerp(alb, met);
        for l in lights {
            let lp = Vec3::new(l.position_radius[0], l.position_radius[1], l.position_radius[2]);
            let to_l = lp - p;
            let d_sq = to_l.length_squared();
            let rad = l.position_radius[3].max(0.05);
            if d_sq >= rad * rad || d_sq < 1e-5 {
                continue;
            }
            let d = d_sq.sqrt();
            let l_dir = to_l / d;
            let ndl = n.dot(l_dir).max(0.0);
            if ndl <= 0.0 {
                continue;
            }
            let ratio = d / rad;
            let win = (1.0 - ratio.powi(4)).max(0.0);
            let atten = (win * win) / (d_sq + 0.25);
            let h = (v + l_dir).normalize();
            let noh = n.dot(h).max(0.0);
            let d_den = (noh * a2 - noh) * noh + 1.0;
            let d_ggx = a2 / (std::f32::consts::PI * d_den * d_den + 1e-6);
            let om = (1.0 - v.dot(h).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let f = f0 + (Vec3::ONE - f0) * om.powi(5);
            let kd = (Vec3::ONE - f) * (1.0 - met);
            let nov = n.dot(v).max(1.0e-4);
            let ggx_v = ndl * (nov * nov * (1.0 - a2) + a2).sqrt();
            let ggx_l = nov * (ndl * ndl * (1.0 - a2) + a2).sqrt();
            let vis_smith = 0.5 / (ggx_v + ggx_l).max(1.0e-5);
            let spec = f * (d_ggx * vis_smith);
            let brdf = kd * (alb / std::f32::consts::PI) + spec;
            let col = Vec3::new(l.color_intensity[0], l.color_intensity[1], l.color_intensity[2]) * l.color_intensity[3];
            let c = brdf * col * (atten * ndl);
            sum[0] += c.x;
            sum[1] += c.y;
            sum[2] += c.z;
        }
        sum
    }

    #[test]
    fn gpu_restir_1024_dynamic_lights_reduces_variance_and_populates_radiance_cache() {
        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(
            wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        ));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).expect("device");

        let w = 64u32;
        let h = 64u32;
        let cam = [0.0, 4.0, 8.0];
        let mut surfaces = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let wx = (x as f32 / w as f32 - 0.5) * 20.0;
                let wz = (y as f32 / h as f32 - 0.5) * 20.0;
                surfaces.push(SurfaceSampleGpu {
                    pos_depth: [wx, 0.0, wz, 10.0],
                    normal_roughness: [0.0, 1.0, 0.0, 0.55],
                    albedo_metallic: [0.75, 0.72, 0.68, 0.0],
                });
            }
        }
        // 1,024 dynamic colored lights across the 20m x 20m floor.
        let mut lights = Vec::with_capacity(1024);
        for i in 0..1024u32 {
            let gx = (i % 32) as f32 / 31.0 - 0.5;
            let gz = (i / 32) as f32 / 31.0 - 0.5;
            lights.push(DynamicLightGpu {
                position_radius: [gx * 19.0, 1.2 + (i % 5) as f32 * 0.25, gz * 19.0, 5.5],
                color_intensity: [
                    0.5 + 0.5 * ((i as f32 * 0.37).sin()),
                    0.5 + 0.5 * ((i as f32 * 0.53 + 2.0).sin()),
                    0.5 + 0.5 * ((i as f32 * 0.71 + 4.0).sin()),
                    3.0,
                ],
                normal_area: [0.0; 4],
            });
        }

        // Exact analytical 1,024-light reference on every pixel.
        let exact: Vec<[f32; 3]> = surfaces
            .iter()
            .map(|s| cpu_exact_direct(s, Vec3::from_array(cam), &lights))
            .collect();

        // 1) Raw 1-frame RIS (no temporal/spatial reuse).
        let mut eng_raw = RestirGiEngine::new(&device, w, h, &lights, &surfaces).expect("restir raw");
        eng_raw.step(&device, &queue, cam, 16, false);
        let (raw_out, _) = eng_raw.readback_radiance(&device, &queue).expect("rb raw");

        // 2) Full Unbiased ReSTIR DI/GI (16 candidates + 12 frames temporal + 4-neighbor spatial MIS + radiance cache).
        let mut eng_restir = RestirGiEngine::new(&device, w, h, &lights, &surfaces).expect("restir");
        for _ in 0..12 {
            eng_restir.step(&device, &queue, cam, 16, true);
        }
        let (restir_out, gi_out) = eng_restir.readback_radiance(&device, &queue).expect("rb restir");

        // Verify: (a) ReSTIR DI luminance RMSE collapses drastically vs single-frame RIS,
        // (b) unbiased mean matches exact 1,024-light ground truth closely, and
        // (c) 4-cascade World-Space Spatial Hash Radiance Cache populates multi-bounce GI cleanly.
        let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let mut raw_luma_mse = 0.0f64;
        let mut restir_luma_mse = 0.0f64;
        let mut exact_mean_luma = 0.0f64;
        let mut restir_mean_luma = 0.0f64;
        let mut avg_m = 0.0f64;
        let mut cache_hits = 0usize;
        for i in 0..surfaces.len() {
            assert!(restir_out[i].iter().all(|v| v.is_finite()));
            assert!(gi_out[i].iter().all(|v| v.is_finite()));
            avg_m += restir_out[i][3] as f64;
            if gi_out[i][3] > 0.5 && luma([gi_out[i][0], gi_out[i][1], gi_out[i][2]]) > 0.01 {
                cache_hits += 1;
            }
            let ex_l = luma(exact[i]) as f64;
            let raw_l = luma([raw_out[i][0], raw_out[i][1], raw_out[i][2]]) as f64;
            let res_l = luma([restir_out[i][0], restir_out[i][1], restir_out[i][2]]) as f64;
            exact_mean_luma += ex_l;
            restir_mean_luma += res_l;
            raw_luma_mse += (raw_l - ex_l).powi(2);
            restir_luma_mse += (res_l - ex_l).powi(2);
        }
        let n_f = surfaces.len() as f64;
        let raw_rmse = (raw_luma_mse / n_f).sqrt();
        let restir_rmse = (restir_luma_mse / n_f).sqrt();
        exact_mean_luma /= n_f;
        restir_mean_luma /= n_f;
        avg_m /= n_f;
        assert!(avg_m > 40.0, "temporal+spatial reuse must grow effective M: {avg_m}");
        assert!(
            restir_rmse < raw_rmse * 0.45,
            "Unbiased ReSTIR must slash luminance RMSE vs single-frame RIS: restir={restir_rmse:.4} vs raw={raw_rmse:.4}"
        );
        let rel_bias = ((restir_mean_luma - exact_mean_luma) / exact_mean_luma.max(1e-4)).abs();
        assert!(
            rel_bias < 0.12,
            "Unbiased ReSTIR mean must track exact 1024-light reference: restir={restir_mean_luma:.4} vs exact={exact_mean_luma:.4}"
        );
        assert!(
            cache_hits > surfaces.len() * 9 / 10,
            "World Radiance Cache must populate >90% of lit pixels: {cache_hits}/{}",
            surfaces.len()
        );
    }

    #[test]
    fn gpu_restir_indirect_gi_multi_bounce_illuminates_occluded_alcove() {
        assert_eq!(RADIANCE_CACHE_CELLS, 262_144);
        assert_eq!(std::mem::size_of::<GiReservoirGpu>(), 64);

        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(
            wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        ));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let has_hw_rt = adapter
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
        let (features, limits, experimental_features) = if has_hw_rt {
            (
                wgpu::Features::EXPERIMENTAL_RAY_QUERY,
                wgpu::Limits::default().using_minimum_supported_acceleration_structure_values(),
                unsafe { wgpu::ExperimentalFeatures::enabled() },
            )
        } else {
            (
                wgpu::Features::empty(),
                wgpu::Limits::default(),
                wgpu::ExperimentalFeatures::default(),
            )
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("aether-restir-gi-test"),
            required_features: features,
            required_limits: limits,
            experimental_features,
            memory_hints: Default::default(),
            trace: Default::default(),
        }))
        .expect("device");

        let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];

        // 1) Verify 262,144-cell Normal-Aware Cache Isolation (no thin-wall leak) + Exponential Decay + Smith GGX.
        let cam = [0.0, 2.0, 4.0];
        let mut surfaces = Vec::with_capacity(64);
        for i in 0..64 {
            let is_top = i < 32;
            surfaces.push(SurfaceSampleGpu {
                // Exact same world position on both sides of a thin wall, opposite normals (+Y vs -Y).
                pos_depth: [0.0, 0.0, 0.0, 4.0],
                normal_roughness: [0.0, if is_top { 1.0 } else { -1.0 }, 0.0, 0.2],
                albedo_metallic: [0.85, 0.82, 0.78, 0.0],
            });
        }
        let bright_light = [DynamicLightGpu {
            position_radius: [0.0, 1.8, 0.5, 10.0],
            color_intensity: [1.0, 0.9, 0.75, 12.0],
            normal_area: [0.0; 4],
        }];
        let mut eng = RestirGiEngine::new(&device, 8, 8, &bright_light, &surfaces).expect("engine");
        for _ in 0..8 {
            eng.step(&device, &queue, cam, 4, true);
        }
        let (direct_lit, gi_lit) = eng.readback_radiance(&device, &queue).expect("rb lit");

        // Exact Height-Correlated Smith GGX match on glossy top surface.
        let exact_top = cpu_exact_direct(&surfaces[0], Vec3::from_array(cam), &bright_light);
        let top_direct_luma = luma([direct_lit[0][0], direct_lit[0][1], direct_lit[0][2]]);
        let exact_top_luma = luma(exact_top);
        let rel_err = (top_direct_luma - exact_top_luma).abs() / exact_top_luma.max(1e-4);
        assert!(
            rel_err < 0.05,
            "Height-Correlated Smith GGX direct luminance must match analytical reference: gpu={top_direct_luma:.4} vs cpu={exact_top_luma:.4}"
        );

        let top_gi_lit = luma([gi_lit[0][0], gi_lit[0][1], gi_lit[0][2]]);
        let bot_gi_lit = luma([gi_lit[32][0], gi_lit[32][1], gi_lit[32][2]]);
        assert!(
            top_gi_lit > 0.05,
            "Lit side must populate 262k radiance cache: {top_gi_lit:.4}"
        );
        assert!(
            bot_gi_lit < 1e-4,
            "Opposite side of thin wall must NOT leak radiance across normal-aware cache: {bot_gi_lit:.6}"
        );

        // Turn off dynamic light and run 24 frames: 224/256 per-frame exponential decay must eliminate stale trails.
        let off_light = [DynamicLightGpu {
            position_radius: [0.0, 1.8, 0.5, 10.0],
            color_intensity: [0.0, 0.0, 0.0, 0.0],
            normal_area: [0.0; 4],
        }];
        eng.update_lights(&queue, &off_light);
        for _ in 0..24 {
            eng.step(&device, &queue, cam, 4, true);
        }
        let (_, gi_decayed) = eng.readback_radiance(&device, &queue).expect("rb decayed");
        let top_gi_decayed = luma([gi_decayed[0][0], gi_decayed[0][1], gi_decayed[0][2]]);
        assert!(
            top_gi_decayed < top_gi_lit * 0.15,
            "262k radiance cache decay must clear stale light: before={top_gi_lit:.4}, after={top_gi_decayed:.4}"
        );

        // 2) Multi-Bounce ReSTIR Indirect GI inside RestirScreenPass for an occluded alcove.
        let w = 64u32;
        let h = 64u32;
        let extent = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test-restir-depth"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&Default::default());
        let aux_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test-restir-aux"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let aux_view = aux_tex.create_view(&Default::default());
        let albedo_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test-restir-albedo"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let albedo_view = albedo_tex.create_view(&Default::default());
        let srgb_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test-restir-srgb"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let srgb_view = srgb_tex.create_view(&Default::default());

        // Populate flat alcove floor at y=1.0, normal=+Y (encoded [128, 255, 128, 200]), diffuse albedo [230, 230, 230, 0].
        let aux_pixels: Vec<[u8; 4]> = vec![[128, 255, 128, 200]; (w * h) as usize];
        let alb_pixels: Vec<[u8; 4]> = vec![[230, 230, 230, 0]; (w * h) as usize];
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: Some(h),
        };
        queue.write_texture(
            aux_tex.as_image_copy(),
            cast_slice(&aux_pixels),
            layout,
            extent,
        );
        queue.write_texture(
            albedo_tex.as_image_copy(),
            cast_slice(&alb_pixels),
            layout,
            extent,
        );
        {
            let mut enc = device.create_command_encoder(&Default::default());
            let _rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test-restir-clear-depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.5),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            drop(_rp);
            queue.submit(Some(enc.finish()));
        }

        // Optional HW RT TLAS: occluder wall at z=1.5 (y in [0.5, 2.6]) blocks 100% of direct rays
        // from the alcove floor (y=1.0, x/z in [-1, 1]) to the light at (0, 2.5, 3.0), while the
        // overhead reflector ceiling at y=3.8 receives direct light and bounces indirect GI into the alcove.
        let tlas_holder = has_hw_rt.then(|| {
            let verts: &[[f32; 3]] = &[
                // Occluder wall at z = 1.5, x in [-4, 4], y in [0.5, 2.6]
                [-4.0, 0.5, 1.5],
                [4.0, 0.5, 1.5],
                [4.0, 2.6, 1.5],
                [-4.0, 2.6, 1.5],
                // Overhead reflector ceiling at y = 3.8, x in [-6, 6], z in [-6, 6]
                [-6.0, 3.8, -6.0],
                [6.0, 3.8, -6.0],
                [6.0, 3.8, 6.0],
                [-6.0, 3.8, 6.0],
            ];
            let indices: &[u32] = &[0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];
            let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("test-alcove-vb"),
                contents: cast_slice(verts),
                usage: wgpu::BufferUsages::BLAS_INPUT,
            });
            let ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("test-alcove-ib"),
                contents: cast_slice(indices),
                usage: wgpu::BufferUsages::BLAS_INPUT,
            });
            let geom_size = wgpu::BlasTriangleGeometrySizeDescriptor {
                vertex_format: wgpu::VertexFormat::Float32x3,
                vertex_count: verts.len() as u32,
                index_format: Some(wgpu::IndexFormat::Uint32),
                index_count: Some(indices.len() as u32),
                flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
            };
            let blas = device.create_blas(
                &wgpu::CreateBlasDescriptor {
                    label: Some("test-alcove-blas"),
                    flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                    update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                },
                wgpu::BlasGeometrySizeDescriptors::Triangles {
                    descriptors: vec![geom_size.clone()],
                },
            );
            let mut tlas = device.create_tlas(&wgpu::CreateTlasDescriptor {
                label: Some("test-alcove-tlas"),
                flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                max_instances: 1,
            });
            let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
            tlas[0] = Some(wgpu::TlasInstance::new(&blas, identity, 0, 0xff));
            let mut enc = device.create_command_encoder(&Default::default());
            enc.build_acceleration_structures(
                [&wgpu::BlasBuildEntry {
                    blas: &blas,
                    geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                        wgpu::BlasTriangleGeometry {
                            size: &geom_size,
                            vertex_buffer: &vbuf,
                            first_vertex: 0,
                            vertex_stride: 12,
                            index_buffer: Some(&ibuf),
                            first_index: Some(0),
                            transform_buffer: None,
                            transform_buffer_offset: None,
                        },
                    ]),
                }],
                [&tlas],
            );
            queue.submit(Some(enc.finish()));
            (blas, tlas)
        });

        let mut screen_pass = RestirScreenPass::new(
            &device,
            w,
            h,
            &depth_view,
            &aux_view,
            &albedo_view,
            has_hw_rt,
        );
        let alcove_light = [DynamicLightGpu {
            position_radius: [0.0, 2.5, 3.0, 16.0],
            color_intensity: [1.0, 0.85, 0.7, 60.0],
            normal_area: [0.0; 4],
        }];
        screen_pass.update_lights(&queue, &alcove_light);

        let vp = glam::camera::rh::proj::directx::orthographic(-1.0, 1.0, -1.0, 1.0, 0.0, 2.0)
            * glam::camera::rh::view::look_at_mat4(
                Vec3::new(0.0, 2.0, 0.0),
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, -1.0),
            );
        let inv_vp = vp.inverse();

        for _ in 0..6 {
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let _clear = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("test-restir-clear-srgb"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &srgb_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    ..Default::default()
                });
            }
            screen_pass.execute_and_composite(
                &device,
                &queue,
                &mut enc,
                vp,
                inv_vp,
                [0.0, 2.0, 0.0],
                8,
                tlas_holder.as_ref().map(|(_, t)| (t, 1)),
                None,
                Some(&srgb_view),
            );
            queue.submit(Some(enc.finish()));
        }

        let rb_bytes = (w * h * 4) as u64;
        let rb = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("test-restir-srgb-rb"),
            size: rb_bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            srgb_tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &rb,
                layout,
            },
            extent,
        );
        queue.submit(Some(enc.finish()));

        let slice = rb.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().expect("recv").expect("map");
        let mapped = slice.get_mapped_range().expect("mapped");
        let pixels: &[[u8; 4]] = cast_slice(&mapped);
        let lit_pixels = pixels
            .iter()
            .filter(|p| p[0] > 4 || p[1] > 4 || p[2] > 4)
            .count();
        drop(mapped);
        rb.unmap();
        assert!(
            lit_pixels > (w * h) as usize / 2,
            "Multi-bounce ReSTIR Indirect GI must illuminate occluded alcove (>50% pixels lit): {lit_pixels}/{}",
            w * h
        );
    }
}
