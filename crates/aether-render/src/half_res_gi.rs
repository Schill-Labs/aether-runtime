//! Dedicated Half-Resolution Multi-Bounce Hardware RT-GI Pass + 3x3 Joint-Bilateral Upsample Composite.
//!
//! Decouples diffuse multi-bounce RT-GI from the full-resolution PBR fragment shader so:
//! - Diffuse GI traces at `(W/2 x H/2)` (4x fewer GI pixels) in a lean opaque-only RT shader
//!   with zero alpha-cutout loops, zero specular VNDF/refraction inlining, and zero SPIR-V register spill.
//! - Full-res PBR keeps crisp deterministic direct sun (with alpha-cutout foliage shadows),
//!   deterministic soft-area point lights, and crisp glossy/metallic reflections.
//! - A fast 3x3 depth+normal joint-bilateral upsample additively composites GI + rough-dielectric
//!   specular into the HDR temporal target while preserving `previous_clip.w` in alpha.

use crate::temporal::HDR_FORMAT;
use bytemuck::{bytes_of, Pod, Zeroable};
use glam::Mat4;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct HalfGiUniforms {
    inv_view_proj: [[f32; 4]; 4],
    full_extent: [u32; 2],
    half_extent: [u32; 2],
    depth_range: [f32; 2],
    _pad: [f32; 2],
}

const HALF_GI_TRACE_WGSL: &str = r#"
enable wgpu_ray_query;

const PI: f32 = 3.14159265359;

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

struct HalfGiUniforms {
    inv_view_proj: mat4x4<f32>,
    full_extent: vec2<u32>,
    half_extent: vec2<u32>,
    depth_range: vec2<f32>,
    _pad: vec2<f32>,
};

struct EnvLightGpu {
    dir_sin_half: vec4<f32>,
    flux_pad: vec4<f32>,
};

struct EnvLightBlock {
    count_pad: vec4<u32>,
    lights: array<EnvLightGpu, 8>,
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
@group(0) @binding(1) var<uniform> point_lights: PointLightBlock;

@group(1) @binding(0) var<uniform> gi: HalfGiUniforms;
@group(1) @binding(1) var scene_depth: texture_depth_2d;
@group(1) @binding(2) var scene_aux: texture_2d<f32>;

@group(2) @binding(0) var environment_diffuse: texture_cube<f32>;
@group(2) @binding(1) var environment_reflection: texture_cube<f32>;
@group(2) @binding(2) var environment_sampler: sampler;
@group(2) @binding(3) var brdf_lut: texture_2d<f32>;
@group(2) @binding(4) var brdf_sampler: sampler;
@group(2) @binding(5) var<uniform> env_lights: EnvLightBlock;

@group(3) @binding(0) var occluders: acceleration_structure;
@group(3) @binding(1) var<storage, read> bounce_materials: array<BounceMaterial>;
@group(3) @binding(2) var<storage, read> bounce_triangles: array<BounceTriangle>;
@group(3) @binding(3) var bounce_atlas: texture_2d<f32>;
@group(3) @binding(4) var bounce_atlas_sampler: sampler;
@group(3) @binding(5) var bounce_mr_atlas: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    let pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(pts[idx], 0.0, 1.0);
}

fn panorama_direction(dir: vec3<f32>) -> vec3<f32> {
    let c = frame.environment.x;
    let s = frame.environment.y;
    return vec3<f32>(c * dir.x - s * dir.z, dir.y, s * dir.x + c * dir.z);
}

fn world_from_panorama(dir: vec3<f32>) -> vec3<f32> {
    let c = frame.environment.x;
    let s = frame.environment.y;
    return vec3<f32>(c * dir.x + s * dir.z, dir.y, -s * dir.x + c * dir.z);
}

fn oct_decode_normal(e: vec2<f32>) -> vec3<f32> {
    var v = vec3<f32>(e.x, e.y, 1.0 - abs(e.x) - abs(e.y));
    if v.z < 0.0 {
        let sx = select(-1.0, 1.0, v.x >= 0.0);
        let sy = select(-1.0, 1.0, v.y >= 0.0);
        let vx = (1.0 - abs(v.y)) * sx;
        let vy = (1.0 - abs(v.x)) * sy;
        v.x = vx;
        v.y = vy;
    }
    return normalize(v);
}

fn pcg3d(v_in: vec3<u32>) -> vec3<u32> {
    var v = v_in * 1664525u + vec3<u32>(1013904223u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v = v ^ (v >> vec3<u32>(16u));
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return v;
}

fn hash_phase3(px: vec2<u32>, frame_index: f32, salt: u32) -> vec3<f32> {
    let h = pcg3d(vec3<u32>(px.x, px.y, u32(frame_index) * 17u + salt));
    return vec3<f32>(h >> vec3<u32>(8u)) * (1.0 / 16777216.0);
}

fn linear_eye_depth(d: f32) -> f32 {
    let near = gi.depth_range.x;
    let far = gi.depth_range.y;
    return near * far / max(far - d * (far - near), 1.0e-5);
}

fn reconstruct_world(fx: u32, fy: u32, depth: f32) -> vec3<f32> {
    let uv = (vec2<f32>(f32(fx), f32(fy)) + vec2<f32>(0.5)) / max(vec2<f32>(gi.full_extent), vec2<f32>(1.0));
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, depth, 1.0);
    let wp = gi.inv_view_proj * ndc;
    return wp.xyz / max(wp.w, 1.0e-6);
}

fn trace_visibility(origin: vec3<f32>, direction: vec3<f32>) -> f32 {
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(5u, 0xffu, 0.0004, 1e5, origin, direction));
    rayQueryProceed(&ray);
    return select(0.0, 1.0, rayQueryGetCommittedIntersection(&ray).kind == RAY_QUERY_INTERSECTION_NONE);
}

fn point_visibility(origin: vec3<f32>, direction: vec3<f32>, max_dist: f32) -> f32 {
    let t_max = max(max_dist - 0.02, 0.01);
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(5u, 0xffu, 0.004, t_max, origin, direction));
    rayQueryProceed(&ray);
    return select(0.0, 1.0, rayQueryGetCommittedIntersection(&ray).kind == RAY_QUERY_INTERSECTION_NONE);
}

fn trace_closest_hit(origin: vec3<f32>, direction: vec3<f32>) -> RayIntersection {
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(1u, 0xffu, 0.0004, 1e5, origin, direction));
    rayQueryProceed(&ray);
    return rayQueryGetCommittedIntersection(&ray);
}

fn shade_gi_bounce(
    instance_id: u32,
    primitive_index: u32,
    bary: vec2<f32>,
    hit_pos: vec3<f32>,
    ray_dir: vec3<f32>,
    phase: f32,
) -> vec3<f32> {
    let mat_count = arrayLength(&bounce_materials);
    if instance_id >= mat_count {
        return vec3<f32>(0.0);
    }
    let mat_albedo_m = bounce_materials[instance_id].albedo_metallic;
    let mat_emissive_r = bounce_materials[instance_id].emissive_roughness;
    let mat_tri_info = bounce_materials[instance_id].tri_info;
    let mat_atlas_rect = bounce_materials[instance_id].atlas_rect;
    let mat_mr_rect = bounce_materials[instance_id].mr_atlas_rect;
    var albedo = mat_albedo_m.rgb;
    var metallic = mat_albedo_m.w;
    var hit_roughness = mat_emissive_r.w;
    var emissive = mat_emissive_r.rgb;
    var hit_n = normalize(-ray_dir);

    let tri_total = arrayLength(&bounce_triangles);
    if primitive_index < mat_tri_info.y {
        let tri_idx = mat_tri_info.x + primitive_index;
        if tri_idx < tri_total {
            let tri = bounce_triangles[tri_idx];
            let tri_albedo_m = tri.albedo_metallic;
            let tri_emissive_r = tri.emissive_roughness;
            let w1 = bary.x;
            let w2 = bary.y;
            let w0 = max(1.0 - w1 - w2, 0.0);
            let uv = fract(w0 * tri.uv0_uv1.xy + w1 * tri.uv0_uv1.zw + w2 * tri.uv2_n0xy.xy);
            if mat_atlas_rect.z > 0.0 {
                let tex_rgb = textureSampleLevel(
                    bounce_atlas,
                    bounce_atlas_sampler,
                    mat_atlas_rect.xy + uv * mat_atlas_rect.zw,
                    0.0,
                ).rgb;
                albedo = tex_rgb * mat_albedo_m.rgb;
            } else {
                albedo = tri_albedo_m.rgb * mat_albedo_m.rgb;
            }
            if mat_mr_rect.z > 0.0 {
                let mr_tex = textureSampleLevel(
                    bounce_mr_atlas,
                    bounce_atlas_sampler,
                    mat_mr_rect.xy + uv * mat_mr_rect.zw,
                    0.0,
                ).rg;
                metallic = clamp(mr_tex.r * mat_albedo_m.w, 0.0, 1.0);
                hit_roughness = clamp(mr_tex.g * mat_emissive_r.w, 0.04, 1.0);
            } else {
                metallic = clamp(tri_albedo_m.w * mat_albedo_m.w, 0.0, 1.0);
                hit_roughness = clamp(tri_emissive_r.w * mat_emissive_r.w, 0.04, 1.0);
            }
            emissive = tri_emissive_r.rgb;
            let n0 = oct_decode_normal(tri.uv2_n0xy.zw);
            let n1 = oct_decode_normal(tri.n1xy_n2xy.xy);
            let n2 = oct_decode_normal(tri.n1xy_n2xy.zw);
            let n_sum = w0 * n0 + w1 * n1 + w2 * n2;
            if dot(n_sum, n_sum) > 1.0e-6 {
                let un = normalize(n_sum);
                hit_n = select(un, -un, dot(un, ray_dir) > 0.0);
            }
        }
    }

    let rho = clamp(albedo * (1.0 - metallic), vec3<f32>(0.0), vec3<f32>(0.85));
    let axis2 = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(hit_n.y) > 0.9);
    let t2 = normalize(cross(axis2, hit_n));
    let b2 = cross(hit_n, t2);
    let r2_sq = fract(phase * 1.6180339 + 0.37);
    let phi2 = phase * 6.2831853 + 2.39996323;
    let dir2 = sqrt(1.0 - r2_sq) * hit_n + sqrt(r2_sq) * (cos(phi2) * t2 + sin(phi2) * b2);
    let bounce_vis = trace_visibility(hit_pos + 0.008 * hit_n, dir2);

    let sky_irrad = select(
        mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, hit_n.y * 0.5 + 0.5),
        textureSampleLevel(environment_diffuse, environment_sampler, panorama_direction(hit_n), 0.0).rgb,
        frame.environment.w != 0.0,
    );
    let f0_hit = mix(vec3<f32>(0.04), albedo, metallic);
    let hit_refl = reflect(ray_dir, hit_n);
    let env_spec_hit = select(
        mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, hit_refl.y * 0.5 + 0.5),
        textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(hit_refl), clamp(hit_roughness * 4.0, 0.0, 4.0)).rgb,
        frame.environment.w != 0.0,
    );

    var direct_hit = vec3<f32>(0.0);
    if frame.light_dir.w > 0.0 {
        let l = normalize(frame.light_dir.xyz);
        let ndotl = max(dot(hit_n, l), 0.0);
        if ndotl > 0.0 {
            let sun_vis = trace_visibility(hit_pos + 0.015 * hit_n, l);
            direct_hit = (frame.light_color.xyz * frame.light_dir.w / PI) * ndotl * sun_vis;
        }
    }

    // Deterministic bounce point lights at half-res (zero bounce point-light variance, only ~0.25 rays/full-px).
    let b_light_count = min(point_lights.count_flags.x, 128u);
    if b_light_count > 0u {
        let trace_b_pl = b_light_count <= 8u;
        for (var li = 0u; li < b_light_count; li += 1u) {
            let pl = point_lights.lights[li];
            let to_l = pl.position_radius.xyz - hit_pos;
            let d_sq = dot(to_l, to_l);
            let rad = pl.position_radius.w;
            if d_sq >= rad * rad || d_sq < 1.0e-5 {
                continue;
            }
            let d = sqrt(d_sq);
            let l_p = to_l / d;
            let ndl = max(dot(hit_n, l_p), 0.0);
            if ndl <= 0.0 {
                continue;
            }
            var cone = 1.0;
            let outer_c = pl.direction_cone.w;
            if outer_c > -0.999 {
                let ct = dot(-l_p, normalize(pl.direction_cone.xyz));
                if ct <= outer_c {
                    continue;
                }
                cone = smoothstep(outer_c, min(outer_c + 0.12, 0.999), ct);
            }
            let b_pl_vis = select(bounce_vis, point_visibility(hit_pos + 0.012 * hit_n, l_p, d), trace_b_pl);
            if b_pl_vis <= 0.0 {
                continue;
            }
            let ratio = d / rad;
            let r2 = ratio * ratio;
            let win = max(1.0 - r2 * r2, 0.0);
            let atten = (win * win) / max(d_sq, 0.001) * cone;
            direct_hit += (pl.color_intensity.rgb * pl.color_intensity.w / PI) * ndl * atten * b_pl_vis;
        }
    }

    let inv_ibl = 1.0 / max(frame.ibl_sky.w, 1.0e-4);
    var nee_bounce = vec3<f32>(0.0);
    let env_lc = min(env_lights.count_pad.x, 8u);
    if env_lc > 0u {
        let stochastic_nee = frame.rt_params.z != 0.0 && env_lc > 1u;
        let k_pick = u32(fract(phase * 3.1739 + 0.13) * f32(env_lc)) % env_lc;
        let k_start = select(0u, k_pick, stochastic_nee);
        let k_end = select(env_lc, k_pick + 1u, stochastic_nee);
        let nee_w = select(1.0, f32(env_lc), stochastic_nee);
        for (var k = k_start; k < k_end; k += 1u) {
            let el = env_lights.lights[k];
            let l_k = world_from_panorama(el.dir_sin_half.xyz);
            let ndotl_k = max(dot(hit_n, l_k), 0.0);
            if ndotl_k > 0.0 {
                let nee_vis = trace_visibility(hit_pos + 0.006 * hit_n, l_k);
                nee_bounce += el.flux_pad.rgb * (ndotl_k / PI) * nee_vis * nee_w;
            }
        }
    }

    let enclosure_est = select(1.0, 0.35, bounce_vis > 0.5);
    let rho_luma = dot(rho, vec3<f32>(0.2126, 0.7152, 0.0722));
    let rho_bounce = mix(rho, vec3<f32>(rho_luma), 0.35);
    let multi_bounce_direct = vec3<f32>(1.0) / max(vec3<f32>(1.0) - rho_bounce * enclosure_est * 0.92, vec3<f32>(0.25));
    let diffuse_bounce = albedo * (1.0 - metallic) * (sky_irrad * bounce_vis + nee_bounce + direct_hit * inv_ibl * multi_bounce_direct);
    let hit_nov = clamp(abs(dot(hit_n, ray_dir)), 0.0, 1.0);
    let f_hit = f0_hit + (vec3<f32>(1.0) - f0_hit) * pow(1.0 - hit_nov, 5.0) * 0.45;
    let spec_bounce = f_hit * (env_spec_hit * bounce_vis + nee_bounce);
    return diffuse_bounce + spec_bounce + emissive * inv_ibl;
}

@fragment
fn fs_trace_half_gi(@builtin(position) screen: vec4<f32>) -> @location(0) vec4<f32> {
    let hx = u32(screen.x);
    let hy = u32(screen.y);
    let f_idx = u32(frame.rt_params.z);
    let qx = f_idx & 1u;
    let qy = (f_idx >> 1u) & 1u;
    let fx = min(hx * 2u + qx, gi.full_extent.x - 1u);
    let fy = min(hy * 2u + qy, gi.full_extent.y - 1u);
    let f_coord = vec2<i32>(i32(fx), i32(fy));

    let depth = textureLoad(scene_depth, f_coord, 0);
    if depth >= 1.0 {
        return vec4<f32>(0.0);
    }
    let eye_depth = linear_eye_depth(depth);
    let world_pos = reconstruct_world(fx, fy, depth);
    let aux = textureLoad(scene_aux, f_coord, 0);
    let n = normalize(aux.xyz * 2.0 - vec3<f32>(1.0));
    let origin = world_pos + max(0.004, 0.0005 * eye_depth) * n;

    let base_irradiance = select(
        mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, n.y * 0.5 + 0.5),
        textureSampleLevel(environment_diffuse, environment_sampler, panorama_direction(n), 0.0).rgb,
        frame.environment.w != 0.0,
    );

    let count = max(u32(frame.rt_params.x), 1u);
    let eff_count = select(1u, 2u, count >= 3u);
    let axis = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.9);
    let tangent = normalize(cross(axis, n));
    let bitangent = cross(n, tangent);
    let ph = hash_phase3(vec2<u32>(fx, fy), frame.rt_params.z, 1u);
    let radial_offset = select(0.5, ph.x, frame.rt_params.z != 0.0);
    let phi_offset = ph.y * 6.2831853;
    let sky_mip = 0.5;

    var mc_accum = vec3<f32>(0.0);
    var hit_count = 0u;
    for (var i = 0u; i < eff_count; i += 1u) {
        let radial_sq = (f32(i) + radial_offset) / f32(eff_count);
        let phi = f32(i) * 2.39996323 + phi_offset;
        let direction = sqrt(1.0 - radial_sq) * n
            + sqrt(radial_sq) * (cos(phi) * tangent + sin(phi) * bitangent);
        let hit = trace_closest_hit(origin, direction);
        if hit.kind != RAY_QUERY_INTERSECTION_NONE {
            let hit_pos = origin + direction * hit.t;
            mc_accum += shade_gi_bounce(
                hit.instance_custom_data,
                hit.primitive_index,
                hit.barycentrics,
                hit_pos,
                direction,
                fract(ph.z + f32(i) * 0.381966),
            );
            hit_count += 1u;
        } else {
            let sky_miss = select(
                mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, direction.y * 0.5 + 0.5),
                textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(direction), sky_mip).rgb,
                frame.environment.w != 0.0,
            );
            mc_accum += sky_miss;
        }
    }
    if hit_count == 0u {
        return vec4<f32>(base_irradiance, eye_depth);
    }
    return vec4<f32>(mc_accum / f32(eff_count), eye_depth);
}
"#;

const HALF_GI_COMPOSITE_WGSL: &str = r#"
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

struct HalfGiUniforms {
    inv_view_proj: mat4x4<f32>,
    full_extent: vec2<u32>,
    half_extent: vec2<u32>,
    depth_range: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;

@group(1) @binding(0) var<uniform> gi: HalfGiUniforms;
@group(1) @binding(1) var scene_depth: texture_depth_2d;
@group(1) @binding(2) var scene_aux: texture_2d<f32>;
@group(1) @binding(3) var scene_albedo: texture_2d<f32>;
@group(1) @binding(4) var half_gi_tex: texture_2d<f32>;

@group(2) @binding(3) var brdf_lut: texture_2d<f32>;
@group(2) @binding(4) var brdf_sampler: sampler;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    let pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(pts[idx], 0.0, 1.0);
}

fn linear_eye_depth(d: f32) -> f32 {
    let near = gi.depth_range.x;
    let far = gi.depth_range.y;
    return near * far / max(far - d * (far - near), 1.0e-5);
}

fn reconstruct_world(fx: u32, fy: u32, depth: f32) -> vec3<f32> {
    let uv = (vec2<f32>(f32(fx), f32(fy)) + vec2<f32>(0.5)) / max(vec2<f32>(gi.full_extent), vec2<f32>(1.0));
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, depth, 1.0);
    let wp = gi.inv_view_proj * ndc;
    return wp.xyz / max(wp.w, 1.0e-6);
}

@fragment
fn fs_composite_half_gi(@builtin(position) screen: vec4<f32>) -> @location(0) vec4<f32> {
    let fx = u32(screen.x);
    let fy = u32(screen.y);
    let f_coord = vec2<i32>(i32(fx), i32(fy));
    let center_depth = textureLoad(scene_depth, f_coord, 0);
    if center_depth >= 1.0 {
        discard;
    }

    let c_eye = linear_eye_depth(center_depth);
    let c_aux = textureLoad(scene_aux, f_coord, 0);
    let c_n = normalize(c_aux.xyz * 2.0 - vec3<f32>(1.0));
    let c_r = max(c_aux.w, 0.04);
    let alb_met = textureLoad(scene_albedo, f_coord, 0);
    let albedo = alb_met.rgb;
    let metallic = alb_met.a;

    let f_idx = u32(frame.rt_params.z);
    let qx = i32(f_idx & 1u);
    let qy = i32((f_idx >> 1u) & 1u);
    let full_max = vec2<i32>(i32(gi.full_extent.x) - 1, i32(gi.full_extent.y) - 1);
    let half_max = vec2<i32>(i32(gi.half_extent.x) - 1, i32(gi.half_extent.y) - 1);
    let hc = vec2<i32>(i32(fx >> 1u), i32(fy >> 1u));
    let inv_depth_sigma = 1.0 / max(0.035 * c_eye, 0.04);

    var gi_sum = vec3<f32>(0.0);
    var w_sum = 0.0;
    for (var dy = -1; dy <= 1; dy += 1) {
        for (var dx = -1; dx <= 1; dx += 1) {
            let tap = clamp(hc + vec2<i32>(dx, dy), vec2<i32>(0), half_max);
            let tap_gi = textureLoad(half_gi_tex, tap, 0);
            if tap_gi.a <= 0.0 {
                continue;
            }
            let n_coord = clamp(tap * 2 + vec2<i32>(qx, qy), vec2<i32>(0), full_max);
            let tap_aux = textureLoad(scene_aux, n_coord, 0);
            let tap_n = normalize(tap_aux.xyz * 2.0 - vec3<f32>(1.0));
            let w_d = exp(-abs(tap_gi.a - c_eye) * inv_depth_sigma);
            let dn = max(dot(c_n, tap_n), 0.0);
            let dn2 = dn * dn;
            let dn4 = dn2 * dn2;
            let dn8 = dn4 * dn4;
            let w_n = dn8 * dn8;
            let w_s = select(select(0.25, 0.5, dx == 0 || dy == 0), 1.0, dx == 0 && dy == 0);
            let w = w_d * w_n * w_s + select(0.0, 1.0e-5, dx == 0 && dy == 0);
            gi_sum += tap_gi.rgb * w;
            w_sum += w;
        }
    }
    let gi_irrad = select(vec3<f32>(0.0), gi_sum / w_sum, w_sum > 1.0e-6);

    let world_pos = reconstruct_world(fx, fy, center_depth);
    let v = normalize(frame.camera_pos.xyz - world_pos);
    let NoV = clamp(dot(c_n, v), 1.0e-4, 1.0);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let dfg = textureSampleLevel(brdf_lut, brdf_sampler, vec2<f32>(NoV, clamp(c_r, 0.01, 1.0)), 0.0).rg;
    let FssEss = f0 * dfg.x + vec3<f32>(dfg.y);
    let Ess = dfg.x + dfg.y;
    let Ems = max(1.0 - Ess, 0.0);
    let w_ms = vec3<f32>(1.0) + f0 * (Ems / max(Ess, 1.0e-4));

    let has_spec_rt = frame.rt_params.y > 0.0;
    var kd_rt: vec3<f32>;
    var rough_spec = vec3<f32>(0.0);
    if has_spec_rt {
        let spec_term_f = select(FssEss, FssEss * w_ms, frame.environment.w != 0.0);
        let base_f = clamp(dot(spec_term_f, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
        kd_rt = albedo * (1.0 - metallic) * (1.0 - base_f);
        if c_r >= 0.40 && metallic < 0.20 && frame.rt_params.y <= 2.0 {
            rough_spec = spec_term_f * gi_irrad;
        }
    } else {
        let Favg = f0 + (vec3<f32>(1.0) - f0) / 21.0;
        let FmsEms = Ems * FssEss * Favg / max(vec3<f32>(1.0) - Favg * Ems, vec3<f32>(1.0e-4));
        let spec_brdf = FssEss + FmsEms;
        kd_rt = albedo * (1.0 - metallic) * max(vec3<f32>(1.0) - spec_brdf, vec3<f32>(0.0));
    }

    let gi_hdr = (kd_rt * gi_irrad + rough_spec) * frame.ibl_sky.w;
    return vec4<f32>(gi_hdr, 0.0);
}
"#;

pub(crate) struct HalfResGiPass {
    full_width: u32,
    full_height: u32,
    half_width: u32,
    half_height: u32,
    uniform_buf: wgpu::Buffer,
    _half_gi_tex: wgpu::Texture,
    half_gi_view: wgpu::TextureView,
    trace_bgl: wgpu::BindGroupLayout,
    trace_bg: wgpu::BindGroup,
    composite_bgl: wgpu::BindGroupLayout,
    composite_bg: wgpu::BindGroup,
    trace_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,
}

impl HalfResGiPass {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        full_width: u32,
        full_height: u32,
        frame_bgl: &wgpu::BindGroupLayout,
        env_bgl: &wgpu::BindGroupLayout,
        ray_shadows_bgl: &wgpu::BindGroupLayout,
        depth_view: &wgpu::TextureView,
        aux_view: &wgpu::TextureView,
        albedo_view: &wgpu::TextureView,
    ) -> Self {
        let half_width = full_width.div_ceil(2).max(1);
        let half_height = full_height.div_ceil(2).max(1);

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-half-gi-uniform"),
            size: std::mem::size_of::<HalfGiUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let (half_gi_tex, half_gi_view) = create_half_gi_target(device, half_width, half_height);

        let trace_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-half-gi-trace-bgl"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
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

        let composite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-half-gi-composite-bgl"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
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

        let trace_bg = create_trace_bg(device, &trace_bgl, &uniform_buf, depth_view, aux_view);
        let composite_bg = create_composite_bg(
            device,
            &composite_bgl,
            &uniform_buf,
            depth_view,
            aux_view,
            albedo_view,
            &half_gi_view,
        );

        let trace_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-half-gi-trace-shader"),
            source: wgpu::ShaderSource::Wgsl(HALF_GI_TRACE_WGSL.into()),
        });
        let trace_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-half-gi-trace-layout"),
            bind_group_layouts: &[
                Some(frame_bgl),
                Some(&trace_bgl),
                Some(env_bgl),
                Some(ray_shadows_bgl),
            ],
            immediate_size: 0,
        });
        let trace_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-half-gi-trace-pipeline"),
            layout: Some(&trace_layout),
            vertex: wgpu::VertexState {
                module: &trace_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &trace_shader,
                entry_point: Some("fs_trace_half_gi"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let comp_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-half-gi-composite-shader"),
            source: wgpu::ShaderSource::Wgsl(HALF_GI_COMPOSITE_WGSL.into()),
        });
        let comp_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-half-gi-composite-layout"),
            bind_group_layouts: &[Some(frame_bgl), Some(&composite_bgl), Some(env_bgl)],
            immediate_size: 0,
        });
        let composite_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-half-gi-composite-pipeline"),
            layout: Some(&comp_layout),
            vertex: wgpu::VertexState {
                module: &comp_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &comp_shader,
                entry_point: Some("fs_composite_half_gi"),
                compilation_options: Default::default(),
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
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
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
            uniform_buf,
            _half_gi_tex: half_gi_tex,
            half_gi_view,
            trace_bgl,
            trace_bg,
            composite_bgl,
            composite_bg,
            trace_pipeline,
            composite_pipeline,
        }
    }

    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        full_width: u32,
        full_height: u32,
        depth_view: &wgpu::TextureView,
        aux_view: &wgpu::TextureView,
        albedo_view: &wgpu::TextureView,
    ) {
        self.full_width = full_width;
        self.full_height = full_height;
        self.half_width = full_width.div_ceil(2).max(1);
        self.half_height = full_height.div_ceil(2).max(1);
        let (tex, view) = create_half_gi_target(device, self.half_width, self.half_height);
        self._half_gi_tex = tex;
        self.half_gi_view = view;
        self.trace_bg = create_trace_bg(
            device,
            &self.trace_bgl,
            &self.uniform_buf,
            depth_view,
            aux_view,
        );
        self.composite_bg = create_composite_bg(
            device,
            &self.composite_bgl,
            &self.uniform_buf,
            depth_view,
            aux_view,
            albedo_view,
            &self.half_gi_view,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        inv_view_proj: Mat4,
        depth_range: [f32; 2],
        frame_bg: &wgpu::BindGroup,
        env_bg: &wgpu::BindGroup,
        ray_shadows_bg: &wgpu::BindGroup,
        hdr_target: &wgpu::TextureView,
    ) {
        let u = HalfGiUniforms {
            inv_view_proj: inv_view_proj.to_cols_array_2d(),
            full_extent: [self.full_width, self.full_height],
            half_extent: [self.half_width, self.half_height],
            depth_range,
            _pad: [0.0; 2],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&u));

        // Pass 1: Trace diffuse multi-bounce RT-GI at half resolution.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-half-gi-trace-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.half_gi_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.trace_pipeline);
            pass.set_bind_group(0, frame_bg, &[]);
            pass.set_bind_group(1, &self.trace_bg, &[]);
            pass.set_bind_group(2, env_bg, &[]);
            pass.set_bind_group(3, ray_shadows_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // Pass 2: 3x3 Joint-Bilateral Upsample + Additive HDR Composite (preserves previous_clip.w in alpha).
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-half-gi-composite-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: hdr_target,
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
            pass.set_pipeline(&self.composite_pipeline);
            pass.set_bind_group(0, frame_bg, &[]);
            pass.set_bind_group(1, &self.composite_bg, &[]);
            pass.set_bind_group(2, env_bg, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

fn create_half_gi_target(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-half-gi-target"),
        size: wgpu::Extent3d {
            width,
            height,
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

fn create_trace_bg(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    depth_view: &wgpu::TextureView,
    aux_view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-half-gi-trace-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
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
    })
}

fn create_composite_bg(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    depth_view: &wgpu::TextureView,
    aux_view: &wgpu::TextureView,
    albedo_view: &wgpu::TextureView,
    half_gi_view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-half-gi-composite-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(depth_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(aux_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(albedo_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(half_gi_view),
            },
        ],
    })
}
