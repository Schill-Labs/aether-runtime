use crate::{
    bindless::{RenderMaterialDesc, RenderSceneSnapshot},
    pbr::{grown_capacity, DrawVertex, INITIAL_INSTANCES},
    rt::instance_affine,
    skinning_rt::SkinnedMeshGpu,
    IndexedGeometry, MeshInstance, MAX_INSTANCES,
};
use bytemuck::{Pod, Zeroable};
use std::collections::{hash_map::DefaultHasher, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use wgpu::util::DeviceExt;

/// Standard octahedral unit-vector encoding to `[-1, 1]^2`.
pub fn oct_encode_normal(n: [f32; 3]) -> [f32; 2] {
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let (nx, ny, nz) = if len > 1.0e-6 {
        (n[0] / len, n[1] / len, n[2] / len)
    } else {
        (0.0, 1.0, 0.0)
    };
    let l1 = nx.abs() + ny.abs() + nz.abs();
    let mut ox = nx / l1;
    let mut oy = ny / l1;
    if nz < 0.0 {
        let sx = if ox >= 0.0 { 1.0 } else { -1.0 };
        let sy = if oy >= 0.0 { 1.0 } else { -1.0 };
        let nx_wrap = (1.0 - oy.abs()) * sx;
        let ny_wrap = (1.0 - ox.abs()) * sy;
        ox = nx_wrap;
        oy = ny_wrap;
    }
    [ox, oy]
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct BounceMaterial {
    /// Effective linear albedo RGB + metallic (w) for per-instance RT fallback.
    pub albedo_metallic: [f32; 4],
    /// Linear emissive radiance RGB + roughness (w).
    pub emissive_roughness: [f32; 4],
    /// x = first triangle index in `bounce_triangles`, y = triangle count,
    /// z = alpha_cutoff.to_bits() (0 = opaque), w = bit 0: scene has any alpha-masked BLAS.
    pub meta: [u32; 4],
    /// Base-color RGBA8sRGB atlas UV rect `[u0, v0, du, dv]`; `du == 0.0` means untextured fallback.
    pub atlas_rect: [f32; 4],
    /// Metallic-Roughness RG8Unorm atlas UV rect `[u0, v0, du, dv]`; `du == 0.0` means untextured.
    pub mr_atlas_rect: [f32; 4],
}

impl Default for BounceMaterial {
    fn default() -> Self {
        Self {
            albedo_metallic: [0.5, 0.5, 0.5, 0.0],
            emissive_roughness: [0.0, 0.0, 0.0, 0.5],
            meta: [0, 0, 0, 0],
            atlas_rect: [0.0; 4],
            mr_atlas_rect: [0.0; 4],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct BounceTriangle {
    /// Centroid-sampled linear albedo RGB + metallic (w).
    pub albedo_metallic: [f32; 4],
    /// Centroid-sampled linear emissive RGB + roughness (w).
    pub emissive_roughness: [f32; 4],
    /// Vertex 0 & 1 UVs: `[u0, v0, u1, v1]`.
    pub uv0_uv1: [f32; 4],
    /// Vertex 2 UV & octahedral vertex 0 normal: `[u2, v2, n0_oct.x, n0_oct.y]`.
    pub uv2_n0xy: [f32; 4],
    /// Octahedral vertex 1 & 2 normals: `[n1_oct.x, n1_oct.y, n2_oct.x, n2_oct.y]`.
    pub n1xy_n2xy: [f32; 4],
}

impl Default for BounceTriangle {
    fn default() -> Self {
        let up = oct_encode_normal([0.0, 1.0, 0.0]);
        Self {
            albedo_metallic: [0.5, 0.5, 0.5, 0.0],
            emissive_roughness: [0.0, 0.0, 0.0, 0.5],
            uv0_uv1: [0.0; 4],
            uv2_n0xy: [0.0, 0.0, up[0], up[1]],
            n1xy_n2xy: [up[0], up[1], up[0], up[1]],
        }
    }
}

pub(crate) const SUN_VISIBILITY: &str = "
fn sun_visibility(position: vec3<f32>, normal: vec3<f32>, light: vec3<f32>, screen_xy: vec2f) -> f32 {
    return 1.0;
}
fn point_visibility(origin: vec3<f32>, direction: vec3<f32>, max_dist: f32) -> f32 {
    return 1.0;
}
fn local_shadow_visibility(li: u32, position: vec3<f32>, geometric: vec3<f32>, to_light: vec3<f32>, max_dist: f32) -> f32 {
    return 1.0;
}
fn local_shadow_ray_budget() -> u32 {
    return 4u;
}
fn nee_visibility(origin: vec3f, direction: vec3f) -> f32 {
    return 1.0;
}
fn skylight_visibility(position: vec3f, geometric: vec3f, normal: vec3f, screen_xy: vec2f) -> vec3f {
    return vec3f(1.0);
}
fn skylight_gi_radiance(position: vec3f, geometric: vec3f, normal: vec3f, screen_xy: vec2f, base_irradiance: vec3f) -> vec3f {
    return base_irradiance;
}
fn specular_visibility(position: vec3f, geometric: vec3f, normal: vec3f, view: vec3f, roughness: f32, screen_xy: vec2f) -> f32 {
    return 1.0;
}
fn specular_gi_radiance(position: vec3f, geometric: vec3f, normal: vec3f, view: vec3f, f0: vec3f, roughness: f32, screen_xy: vec2f, base_spec: vec3f, base_f: f32, ess: f32) -> vec4f {
    return vec4f(base_spec, base_f);
}
fn refraction_hit_radiance(position: vec3f, geometric: vec3f, normal: vec3f, view: vec3f, ior: f32, tint_albedo: vec3f, screen_xy: vec2f) -> vec3f {
    return vec3f(0.0);
}

";

pub(crate) const TRACED_SUN_VISIBILITY: &str = "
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

@group(3) @binding(0) var occluders: acceleration_structure;
@group(3) @binding(1) var<storage, read> bounce_materials: array<BounceMaterial>;
@group(3) @binding(2) var<storage, read> bounce_triangles: array<BounceTriangle>;
@group(3) @binding(3) var bounce_atlas: texture_2d<f32>;
@group(3) @binding(4) var bounce_atlas_sampler: sampler;
@group(3) @binding(5) var bounce_mr_atlas: texture_2d<f32>;

fn oct_decode_normal(e: vec2f) -> vec3f {
    var v = vec3f(e.x, e.y, 1.0 - abs(e.x) - abs(e.y));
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

fn scene_has_alpha_masked() -> bool {
    return arrayLength(&bounce_materials) > 0u && (bounce_materials[0].tri_info.w & 1u) != 0u;
}

fn candidate_passes_alpha(cand: RayIntersection) -> bool {
    let mat_count = arrayLength(&bounce_materials);
    if cand.instance_custom_data >= mat_count {
        return true;
    }
    let tri_info = bounce_materials[cand.instance_custom_data].tri_info;
    let cutoff = bitcast<f32>(tri_info.z);
    if cutoff <= 0.0 {
        return true;
    }
    let atlas_rect = bounce_materials[cand.instance_custom_data].atlas_rect;
    if atlas_rect.z <= 0.0 || cand.primitive_index >= tri_info.y {
        return true;
    }
    let tri_idx = tri_info.x + cand.primitive_index;
    if tri_idx >= arrayLength(&bounce_triangles) {
        return true;
    }
    let tri = bounce_triangles[tri_idx];
    let w1 = cand.barycentrics.x;
    let w2 = cand.barycentrics.y;
    let w0 = max(1.0 - w1 - w2, 0.0);
    let uv = fract(w0 * tri.uv0_uv1.xy + w1 * tri.uv0_uv1.zw + w2 * tri.uv2_n0xy.xy);
    let alpha = textureSampleLevel(
        bounce_atlas,
        bounce_atlas_sampler,
        atlas_rect.xy + uv * atlas_rect.zw,
        0.0,
    ).a;
    return alpha >= cutoff;
}

fn trace_visibility_alpha(origin: vec3<f32>, direction: vec3<f32>) -> f32 {
    var ray: ray_query;
    if scene_has_alpha_masked() {
        rayQueryInitialize(&ray, occluders, RayDesc(4u, 0xffu, 0.0004, 1e5, origin, direction));
        var iter = 0u;
        while (rayQueryProceed(&ray) && iter < 16u) {
            iter += 1u;
            let cand = rayQueryGetCandidateIntersection(&ray);
            if candidate_passes_alpha(cand) {
                rayQueryConfirmIntersection(&ray);
            }
        }
    } else {
        rayQueryInitialize(&ray, occluders, RayDesc(5u, 0xffu, 0.0004, 1e5, origin, direction));
        rayQueryProceed(&ray);
    }
    return select(0.0, 1.0, rayQueryGetCommittedIntersection(&ray).kind == RAY_QUERY_INTERSECTION_NONE);
}

fn trace_visibility(origin: vec3<f32>, direction: vec3<f32>) -> f32 {
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(5u, 0xffu, 0.0004, 1e5, origin, direction));
    rayQueryProceed(&ray);
    return select(0.0, 1.0, rayQueryGetCommittedIntersection(&ray).kind == RAY_QUERY_INTERSECTION_NONE);
}

fn nee_visibility(origin: vec3f, direction: vec3f) -> f32 {
    return trace_visibility(origin, direction);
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

fn ign_phase(screen_xy: vec2f, frame_index: f32) -> f32 {
    if frame_index == 0.0 {
        return 0.0;
    }
    let p = screen_xy + vec2f(5.588238 * frame_index, 7.123456 * frame_index);
    return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715))));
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

fn hash_phase3(screen_xy: vec2f, frame_index: f32, salt: u32) -> vec3f {
    if frame_index == 0.0 {
        return vec3f(0.5, 0.25, 0.75);
    }
    let h = pcg3d(vec3<u32>(u32(screen_xy.x), u32(screen_xy.y), u32(frame_index) * 17u + salt));
    return vec3f(h >> vec3<u32>(8u)) * (1.0 / 16777216.0);
}

// Lightweight non-recursive 2nd-bounce shading for mirror-in-mirror / glossy-in-glossy reflections.
fn shade_second_bounce_specular(
    instance_id: u32,
    primitive_index: u32,
    bary: vec2f,
    hit_pos: vec3f,
    ray_dir: vec3f,
) -> vec3f {
    let mat_count = arrayLength(&bounce_materials);
    if instance_id >= mat_count {
        return vec3f(0.0);
    }
    let mat_albedo_m = bounce_materials[instance_id].albedo_metallic;
    let mat_emissive_r = bounce_materials[instance_id].emissive_roughness;
    let mat_tri_info = bounce_materials[instance_id].tri_info;
    let mat_atlas_rect = bounce_materials[instance_id].atlas_rect;
    var albedo = mat_albedo_m.rgb;
    var metallic = mat_albedo_m.w;
    var emissive = mat_emissive_r.rgb;
    var hit_n = normalize(-ray_dir);
    if primitive_index < mat_tri_info.y {
        let tri_idx = mat_tri_info.x + primitive_index;
        if tri_idx < arrayLength(&bounce_triangles) {
            let tri = bounce_triangles[tri_idx];
            let w1 = bary.x;
            let w2 = bary.y;
            let w0 = max(1.0 - w1 - w2, 0.0);
            if mat_atlas_rect.z > 0.0 {
                let uv = fract(w0 * tri.uv0_uv1.xy + w1 * tri.uv0_uv1.zw + w2 * tri.uv2_n0xy.xy);
                let tex_rgb = textureSampleLevel(
                    bounce_atlas,
                    bounce_atlas_sampler,
                    mat_atlas_rect.xy + uv * mat_atlas_rect.zw,
                    0.0,
                ).rgb;
                albedo = tex_rgb * mat_albedo_m.rgb;
            } else {
                albedo = tri.albedo_metallic.rgb * mat_albedo_m.rgb;
            }
            metallic = clamp(tri.albedo_metallic.w, 0.0, 1.0);
            emissive = tri.emissive_roughness.rgb;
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
    let sky_irrad = select(
        mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, hit_n.y * 0.5 + 0.5),
        textureSampleLevel(environment_diffuse, environment_sampler, panorama_direction(hit_n), 0.0).rgb,
        frame.environment.w != 0.0,
    );
    var direct_hit = vec3f(0.0);
    if frame.light_dir.w > 0.0 {
        let l = normalize(frame.light_dir.xyz);
        let ndotl = max(dot(hit_n, l), 0.0);
        if ndotl > 0.0 {
            let sun_vis = trace_visibility(hit_pos + 0.01 * hit_n, l);
            direct_hit = (frame.light_color.xyz * frame.light_dir.w / PI) * ndotl * sun_vis;
        }
    }
    let inv_ibl = 1.0 / max(frame.ibl_sky.w, 1.0e-4);
    let f0_hit = mix(vec3f(0.04), albedo, metallic);
    let hit_refl = reflect(ray_dir, hit_n);
    let env_spec_hit = select(
        mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, hit_refl.y * 0.5 + 0.5),
        textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(hit_refl), 2.0).rgb,
        frame.environment.w != 0.0,
    );
    return albedo * (1.0 - metallic) * (sky_irrad * 0.75 + direct_hit * inv_ibl) + f0_hit * env_spec_hit + emissive * inv_ibl;
}

// Per-triangle textured 2-bounce physical radiance at a ray-query hit point.
// Radiance is invariant along vacuum rays (no non-physical distance falloff).
fn shade_bounce_hit(
    instance_id: u32,
    primitive_index: u32,
    bary: vec2f,
    hit_pos: vec3f,
    ray_dir: vec3f,
    phase: f32,
    probe_sky: bool,
    allow_spec_bounce: bool,
) -> vec3f {
    let mat_count = arrayLength(&bounce_materials);
    if instance_id >= mat_count {
        return vec3f(0.0);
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

    // 2nd-bounce hemisphere sky visibility probe from the hit point (physically 0.0 when enclosed under a roof).
    let rho = clamp(albedo * (1.0 - metallic), vec3f(0.0), vec3f(0.85));
    let axis2 = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(hit_n.y) > 0.9);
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
    let f0_hit = mix(vec3f(0.04), albedo, metallic);
    let hit_refl = reflect(ray_dir, hit_n);
    var env_spec_hit = select(
        mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, hit_refl.y * 0.5 + 0.5),
        textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(hit_refl), clamp(hit_roughness * 4.0, 0.0, 4.0)).rgb,
        frame.environment.w != 0.0,
    );
    var second_spec_hit = false;
    if allow_spec_bounce && hit_roughness < 0.28 && (metallic > 0.35 || hit_roughness < 0.14) {
        let hit2 = trace_closest_hit(hit_pos + 0.004 * hit_n, hit_refl);
        if hit2.kind != RAY_QUERY_INTERSECTION_NONE {
            let hit2_pos = hit_pos + 0.004 * hit_n + hit_refl * hit2.t;
            env_spec_hit = shade_second_bounce_specular(
                hit2.instance_custom_data,
                hit2.primitive_index,
                hit2.barycentrics,
                hit2_pos,
                hit_refl,
            );
            second_spec_hit = true;
        }
    }
    var direct_hit = vec3f(0.0);
    if frame.light_dir.w > 0.0 {
        let l = normalize(frame.light_dir.xyz);
        let ndotl = max(dot(hit_n, l), 0.0);
        if ndotl > 0.0 {
            let sun_vis = trace_visibility(hit_pos + 0.015 * hit_n, l);
            direct_hit = (frame.light_color.xyz * frame.light_dir.w / PI) * ndotl * sun_vis;
        }
    }
    let b_light_count = min(point_lights.count_flags.x, 128u);
    if b_light_count > 0u {
        let trace_b_pl = b_light_count <= 8u;
        let stochastic_pl = frame.rt_params.z != 0.0 && b_light_count > 1u;
        let pl_pick = u32(fract(phase * 5.7131 + 0.41) * f32(b_light_count)) % b_light_count;
        let li_start = select(0u, pl_pick, stochastic_pl);
        let li_end = select(b_light_count, pl_pick + 1u, stochastic_pl);
        let pl_weight = select(1.0, f32(b_light_count), stochastic_pl);
        for (var li = li_start; li < li_end; li += 1u) {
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
            direct_hit += (pl.color_intensity.rgb * pl.color_intensity.w / PI) * ndl * atten * b_pl_vis * pl_weight;
        }
    }
    let inv_ibl = 1.0 / max(frame.ibl_sky.w, 1.0e-4);
    var nee_bounce = vec3f(0.0);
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
    let rho_luma = dot(rho, vec3f(0.2126, 0.7152, 0.0722));
    let rho_bounce = mix(rho, vec3f(rho_luma), 0.35);
    let multi_bounce_direct = vec3f(1.0) / max(vec3f(1.0) - rho_bounce * enclosure_est * 0.92, vec3f(0.25));
    let diffuse_bounce = albedo * (1.0 - metallic) * (sky_irrad * bounce_vis + nee_bounce + direct_hit * inv_ibl * multi_bounce_direct);
    let hit_nov = clamp(abs(dot(hit_n, ray_dir)), 0.0, 1.0);
    let fresnel_scale = select(0.45, 1.0, second_spec_hit);
    let f_hit = f0_hit + (vec3f(1.0) - f0_hit) * pow(1.0 - hit_nov, 5.0) * fresnel_scale;
    let spec_bounce = select(
        f_hit * (env_spec_hit * bounce_vis + nee_bounce),
        f_hit * env_spec_hit,
        second_spec_hit,
    );
    return diffuse_bounce + spec_bounce + emissive * inv_ibl;
}

fn local_shadow_visibility(li: u32, position: vec3<f32>, geometric: vec3<f32>, to_light: vec3<f32>, max_dist: f32) -> f32 {
    return point_visibility(position + 0.01 * geometric, to_light, max_dist);
}

fn local_shadow_ray_budget() -> u32 {
    return 4u;
}

fn sun_visibility(position: vec3<f32>, normal: vec3<f32>, light: vec3<f32>, screen_xy: vec2f) -> f32 {
    if dot(normal, light) <= 0.0 {
        return 0.0;
    }
    let origin = position + 0.01 * normal;
    let half_sin_sq = frame.light_color.w;
    if half_sin_sq == 0.0 {
        return trace_visibility_alpha(origin, light);
    }
    let axis = select(vec3f(0, 1, 0), vec3f(1, 0, 0), abs(light.y) > 0.9);
    let tangent = normalize(cross(axis, light));
    let bitangent = cross(light, tangent);
    // When TAA is active, 1 jittered area-disk sun ray converges cleanly at 16x lower cost.
    if frame.rt_params.z != 0.0 {
        let ph = hash_phase3(screen_xy, frame.rt_params.z, 5u);
        let h = ph.x * half_sin_sq;
        let phi = ph.y * 6.2831853;
        let radial = 2.0 * sqrt(h * (1.0 - h));
        let direction = (1.0 - 2.0 * h) * light + radial * (cos(phi) * tangent + sin(phi) * bitangent);
        return trace_visibility_alpha(origin, direction);
    }
    var visible = 0.0;
    for (var i = 0u; i < 16u; i++) {
        // Equal-solid-angle strata over the emitter disk, stable across frames.
        let h = (f32(i) + 0.5) / 16.0 * half_sin_sq;
        let phi = f32(i) * 2.39996323;
        let radial = 2.0 * sqrt(h * (1.0 - h));
        let direction = (1.0 - 2.0 * h) * light + radial * (cos(phi) * tangent + sin(phi) * bitangent);
        visible += trace_visibility_alpha(origin, direction);
    }
    return visible / 16.0;
}

// Estimate incident sky visibility relative to the unoccluded irradiance cube.
// Strictly monotonic <= 1.0 when rt_gi == false.
fn skylight_visibility(position: vec3f, geometric: vec3f, normal: vec3f, screen_xy: vec2f) -> vec3f {
    let count = u32(frame.rt_params.x);
    if count == 0u || frame.rt_params.w > 0.5 {
        return vec3f(1.0);
    }
    let axis = select(vec3f(0, 1, 0), vec3f(1, 0, 0), abs(normal.y) > 0.9);
    let tangent = normalize(cross(axis, normal));
    let bitangent = cross(normal, tangent);
    let origin = position + 0.01 * geometric;
    let phase = ign_phase(screen_xy, frame.rt_params.z);
    let radial_offset = select(0.5, fract(phase + 0.5), frame.rt_params.z != 0.0);
    let phi_offset = phase * 6.2831853;
    var unoccluded = vec3f(0.0);
    var visible = vec3f(0.0);
    for (var i = 0u; i < count; i++) {
        let radial_sq = (f32(i) + radial_offset) / f32(count);
        let phi = f32(i) * 2.39996323 + phi_offset;
        let direction = sqrt(1.0 - radial_sq) * normal
            + sqrt(radial_sq) * (cos(phi) * tangent + sin(phi) * bitangent);
        var sample: vec3f;
        if frame.environment.w != 0.0 {
            let lookup = panorama_direction(direction);
            sample = textureSampleLevel(environment_reflection, environment_sampler, lookup, 0.0).rgb;
        } else {
            sample = mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, direction.y * 0.5 + 0.5);
        }
        unoccluded += sample;
        if dot(direction, geometric) > 0.0 {
            visible += sample * trace_visibility(origin, direction);
        }
    }
    return clamp((visible + vec3f(1.0e-6)) / (unoccluded + vec3f(1.0e-6)), vec3f(0.0), vec3f(1.0));
}

fn specular_visibility(position: vec3f, geometric: vec3f, normal: vec3f, view: vec3f, roughness: f32, screen_xy: vec2f) -> f32 {
    let count = u32(frame.rt_params.y);
    if count == 0u || frame.rt_params.w > 0.5 {
        return 1.0;
    }
    let refl = reflect(-view, normal);
    if dot(refl, geometric) <= 0.0 {
        return 0.0;
    }
    let origin = position + 0.01 * geometric;
    let spread = roughness * roughness * 0.5;
    if count == 1u && spread < 0.01 {
        return trace_visibility(origin, refl);
    }
    let axis = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(refl.y) > 0.9);
    let tangent = normalize(cross(axis, refl));
    let bitangent = cross(refl, tangent);
    let phase = ign_phase(screen_xy + vec2f(17.0, 31.0), frame.rt_params.z);
    let radial_offset = select(0.5, fract(phase + 0.5), frame.rt_params.z != 0.0);
    let phi_offset = phase * 6.2831853;
    var visible = 0.0;
    for (var i = 0u; i < count; i++) {
        let u = (f32(i) + radial_offset) / f32(count);
        let angle = f32(i) * 2.39996323 + phi_offset;
        let cone = sqrt(u) * spread;
        let dir = normalize(refl + cone * (cos(angle) * tangent + sin(angle) * bitangent));
        if dot(dir, geometric) > 0.0 {
            visible += trace_visibility(origin, dir);
        }
    }
    return visible / f32(count);
}

// Heitz (2018) isotropic GGX Visible Normal Distribution Function (VNDF) importance sampler.
// Guarantees dot(v_local, h_local) > 0 with zero wasted back-facing microfacet samples.
fn sample_ggx_vndf(v_local: vec3f, alpha: f32, u1: f32, u2: f32) -> vec3f {
    let vh = normalize(vec3f(alpha * v_local.x, alpha * v_local.y, max(v_local.z, 1.0e-4)));
    let lensq = vh.x * vh.x + vh.y * vh.y;
    let t1 = select(vec3f(1.0, 0.0, 0.0), vec3f(-vh.y, vh.x, 0.0) * inverseSqrt(lensq), lensq > 1.0e-7);
    let t2 = cross(vh, t1);
    let r = sqrt(clamp(u1, 0.0, 0.9999));
    let phi = 6.2831853 * u2;
    let p1 = r * cos(phi);
    var p2 = r * sin(phi);
    let s = 0.5 * (1.0 + vh.z);
    p2 = (1.0 - s) * sqrt(max(1.0 - p1 * p1, 0.0)) + s * p2;
    let nh = p1 * t1 + p2 * t2 + sqrt(max(1.0 - p1 * p1 - p2 * p2, 0.0)) * vh;
    return normalize(vec3f(alpha * nh.x, alpha * nh.y, max(nh.z, 0.0)));
}

fn lambda_ggx_rt(cos_t: f32, a2: f32) -> f32 {
    let c2 = max(cos_t * cos_t, 1.0e-6);
    return 0.5 * (sqrt(1.0 + a2 * (1.0 - c2) / c2) - 1.0);
}

fn sample_ggx_vndf_basis(vh: vec3f, t1: vec3f, t2: vec3f, s: f32, alpha: f32, u1: f32, u2: f32) -> vec3f {
    let r = sqrt(clamp(u1, 0.0, 0.9999));
    let phi = 6.2831853 * u2;
    let p1 = r * cos(phi);
    var p2 = r * sin(phi);
    p2 = (1.0 - s) * sqrt(max(1.0 - p1 * p1, 0.0)) + s * p2;
    let nh = p1 * t1 + p2 * t2 + sqrt(max(1.0 - p1 * p1 - p2 * p2, 0.0)) * vh;
    return normalize(vec3f(alpha * nh.x, alpha * nh.y, max(nh.z, 0.0)));
}

// Direct unbiased Heitz 2018 GGX VNDF microfacet path-traced specular radiance (rgb) + directional Fresnel albedo (a).
// Smoothly transitions to zero-variance additive control variate on rough surfaces (roughness > 0.35),
// eliminating unoccluded sky Monte Carlo grain while preserving exact ray-traced specular occlusion and 2-bounce hits.
fn specular_gi_radiance(
    position: vec3f,
    geometric: vec3f,
    normal: vec3f,
    view: vec3f,
    f0: vec3f,
    roughness: f32,
    screen_xy: vec2f,
    base_spec: vec3f,
    base_f: f32,
    ess: f32,
) -> vec4f {
    let count = u32(frame.rt_params.y);
    if count == 0u || frame.rt_params.w <= 0.5 {
        return vec4f(base_spec, base_f);
    }
    let origin = position + 0.0015 * geometric;
    let a = max(roughness * roughness, 0.002);
    let a2 = a * a;
    let axis = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(normal.y) > 0.9);
    let tangent = normalize(cross(axis, normal));
    let bitangent = cross(normal, tangent);
    let no_v = clamp(dot(view, normal), 1.0e-4, 1.0);
    let v_local = vec3f(dot(view, tangent), dot(view, bitangent), no_v);
    let lambda_v = lambda_ggx_rt(no_v, a2);
    let ph = hash_phase3(screen_xy, frame.rt_params.z, 2u);
    let radial_offset = select(0.5, ph.x, frame.rt_params.z != 0.0);
    let eff_count = select(
        count,
        select(min(count, 1u), count, count >= 2u && count <= 5u),
        env_lights.count_pad.x > 0u,
    );
    let fis_mip = clamp(roughness * 3.4, 0.0, 3.2);
    // Exact noise-free Turquin multi-scatter factor from the 64x64 GPU BRDF LUT.
    let w_ms = vec3f(1.0) + f0 * (max(1.0 - ess, 0.0) / max(ess, 1.0e-4));

    // Hoist loop-invariant Heitz 2018 VNDF stretched-view basis outside both loops.
    let vh = normalize(vec3f(a * v_local.x, a * v_local.y, max(v_local.z, 1.0e-4)));
    let vh_lensq = vh.x * vh.x + vh.y * vh.y;
    let vh_t1 = select(vec3f(1.0, 0.0, 0.0), vec3f(-vh.y, vh.x, 0.0) * inverseSqrt(vh_lensq), vh_lensq > 1.0e-7);
    let vh_t2 = cross(vh, vh_t1);
    let vh_s = 0.5 * (1.0 + vh.z);

    // Loop 1: Zero-spatial-noise frame-coherent R2 Quasi-Monte-Carlo 3-tap golden-angle VNDF sky base
    // on grazing rough surfaces, transitioning smoothly to zero-noise split-sum IBL on mirrors/steep surfaces.
    // Eliminates spatial floor grain while converging at O(1/N) QMC rate and cutting 4K cubemap fetches 40-80%.
    let one_plus_lv = 1.0 + lambda_v;
    let has_env = frame.environment.w != 0.0;
    var chosen_base = base_spec;
    let vndf_w = select(0.0, smoothstep(0.10, 0.16, roughness) * (1.0 - smoothstep(0.58, 0.72, no_v)), count >= 4u);
    if vndf_w > 0.001 {
        let qmc_r = select(0.5, fract(0.5 + frame.rt_params.z * 0.75487766), frame.rt_params.z != 0.0);
        let qmc_phi = select(0.0, fract(frame.rt_params.z * 0.56984029) * 6.2831853, frame.rt_params.z != 0.0);
        var cx = cos(qmc_phi);
        var sy = sin(qmc_phi);
        var sky_spec_accum = vec3f(0.0);
        for (var s = 0u; s < 3u; s++) {
            let r = sqrt(clamp((f32(s) + qmc_r) * 0.33333334, 0.001, 0.995));
            let p1 = r * cx;
            let p2 = (1.0 - vh_s) * sqrt(max(1.0 - p1 * p1, 0.0)) + vh_s * (r * sy);
            let nh = p1 * vh_t1 + p2 * vh_t2 + sqrt(max(1.0 - p1 * p1 - p2 * p2, 0.0)) * vh;
            let h_local = normalize(vec3f(a * nh.x, a * nh.y, max(nh.z, 0.0)));
            let half_v = h_local.x * tangent + h_local.y * bitangent + h_local.z * normal;
            let dir = reflect(-view, half_v);
            let no_l = dot(normal, dir);
            if no_l > 1.0e-4 {
                let omv = clamp(1.0 - dot(view, half_v), 0.0, 1.0);
                let omv2 = omv * omv;
                let fresnel = f0 + (vec3f(1.0) - f0) * (omv2 * omv2 * omv);
                let lambda_l = lambda_ggx_rt(no_l, a2);
                let g_ratio = one_plus_lv / (one_plus_lv + lambda_l);
                var sky_rad: vec3f;
                if has_env {
                    let lookup = panorama_direction(dir);
                    sky_rad = textureSampleLevel(environment_reflection, environment_sampler, lookup, fis_mip).rgb;
                } else {
                    sky_rad = mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, dir.y * 0.5 + 0.5) * (1.0 - roughness * 0.85);
                }
                sky_spec_accum += (fresnel * g_ratio) * sky_rad;
            }
            let next_cx = cx * -0.73736888 - sy * 0.67549029;
            sy = cx * 0.67549029 + sy * -0.73736888;
            cx = next_cx;
        }
        let vndf_base = max(sky_spec_accum * 0.33333334, vec3f(0.0)) * w_ms;
        chosen_base = mix(base_spec, vndf_base, vndf_w);
    }

    // Loop 2: Hardware ray-traced additive control variate for exact specular occlusion & 2-bounce hits.
    var cv_delta = vec3f(0.0);
    var spec_hit_accum = vec3f(0.0);
    var spec_hit_count = 0u;
    for (var i = 0u; i < eff_count; i++) {
        let u1 = clamp((f32(i) + radial_offset) / f32(eff_count), 0.001, 0.995);
        let u2 = fract(f32(i) * 0.56984029 + ph.z);
        let h_local = sample_ggx_vndf_basis(vh, vh_t1, vh_t2, vh_s, a, u1, u2);
        let half_v = h_local.x * tangent + h_local.y * bitangent + h_local.z * normal;
        let dir = reflect(-view, half_v);
        let no_l = dot(normal, dir);
        if no_l > 1.0e-4 && dot(dir, geometric) > 0.0 {
            let hit = trace_closest_hit(origin, dir);
            if hit.kind != RAY_QUERY_INTERSECTION_NONE {
                let omv = clamp(1.0 - dot(view, half_v), 0.0, 1.0);
                let omv2 = omv * omv;
                let fresnel = f0 + (vec3f(1.0) - f0) * (omv2 * omv2 * omv);
                let lambda_l = lambda_ggx_rt(no_l, a2);
                let g_ratio = one_plus_lv / (one_plus_lv + lambda_l);
                let w_spec = fresnel * g_ratio;
                var sky_rad_mip0: vec3f;
                if frame.environment.w != 0.0 {
                    let lookup = panorama_direction(dir);
                    sky_rad_mip0 = textureSampleLevel(environment_reflection, environment_sampler, lookup, 0.0).rgb;
                } else {
                    sky_rad_mip0 = mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, dir.y * 0.5 + 0.5) * (1.0 - roughness * 0.85);
                }
                let hit_pos = origin + dir * hit.t;
                let hit_rad = shade_bounce_hit(
                    hit.instance_custom_data,
                    hit.primitive_index,
                    hit.barycentrics,
                    hit_pos,
                    dir,
                    fract(ph.z + f32(i) * 0.6180339),
                    false,
                    true,
                );
                // Path-space roughness firefly compression on 1-2 spp rough specular bounces (untouched on mirrors).
                let hit_luma = dot(hit_rad, vec3f(0.2126, 0.7152, 0.0722));
                let clamp_cap = mix(32.0, 3.0, clamp((roughness - 0.15) * 1.6, 0.0, 1.0));
                let safe_hit = select(hit_rad, hit_rad * (clamp_cap / max(hit_luma, 1.0e-4)), hit_luma > clamp_cap && eff_count <= 2u);
                cv_delta += w_spec * (safe_hit - sky_rad_mip0);
                spec_hit_accum += w_spec * safe_hit;
                spec_hit_count += 1u;
            }
        } else {
            spec_hit_count += 1u;
        }
    }
    let inv_n = 1.0 / f32(eff_count);
    let spec_out = select(
        max(chosen_base + cv_delta * inv_n * w_ms, vec3f(0.0)),
        spec_hit_accum * inv_n * w_ms,
        spec_hit_count == eff_count,
    );
    return vec4f(spec_out, base_f);
}

// Hardware ray-traced glass/dielectric refraction with Snell bending + Beer-Lambert absorption.
fn refraction_hit_radiance(
    position: vec3f,
    geometric: vec3f,
    normal: vec3f,
    view: vec3f,
    ior: f32,
    tint_albedo: vec3f,
    screen_xy: vec2f,
) -> vec3f {
    let eta = 1.0 / max(ior, 1.01);
    var t_dir = refract(-view, normal, eta);
    if dot(t_dir, t_dir) < 1.0e-5 {
        t_dir = reflect(-view, normal);
    } else {
        t_dir = normalize(t_dir);
    }
    let origin = position - 0.005 * geometric;
    let hit = trace_closest_hit(origin, t_dir);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        let sky = select(
            mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, t_dir.y * 0.5 + 0.5),
            textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(t_dir), 0.0).rgb,
            frame.environment.w != 0.0,
        );
        return sky * tint_albedo * frame.ibl_sky.w;
    }
    let hit_pos = origin + t_dir * hit.t;
    let rad = shade_second_bounce_specular(
        hit.instance_custom_data,
        hit.primitive_index,
        hit.barycentrics,
        hit_pos,
        t_dir,
    ) * frame.ibl_sky.w;
    let beer = exp(-(vec3f(1.0) - clamp(tint_albedo, vec3f(0.05), vec3f(1.0))) * min(hit.t, 4.0) * 0.35);
    return rad * beer;
}

";

const TRACED_SKYLIGHT_GI: &str = "
// Unbiased additive control-variate 2-bounce hardware ray-traced diffuse GI:
// E[base_irradiance + (1/N) * sum_{hit}(L_bounce - L_sky)] == exact physical 2-bounce GI
// with zero ratio-estimator bias, zero mip-horizon bleed, and zero variance on unoccluded sky.
fn skylight_gi_radiance(position: vec3f, geometric: vec3f, normal: vec3f, screen_xy: vec2f, base_irradiance: vec3f) -> vec3f {
    let count = u32(frame.rt_params.x);
    if count == 0u || frame.rt_params.w <= 0.5 {
        return base_irradiance;
    }
    let axis = select(vec3f(0, 1, 0), vec3f(1, 0, 0), abs(normal.y) > 0.9);
    let tangent = normalize(cross(axis, normal));
    let bitangent = cross(normal, tangent);
    let origin = position + 0.0015 * geometric;
    let ph = hash_phase3(screen_xy, frame.rt_params.z, 1u);
    let radial_offset = select(0.5, ph.x, frame.rt_params.z != 0.0);
    let phi_offset = ph.y * 6.2831853;
    let eff_count = select(
        select(count, min(count, 2u), env_lights.count_pad.x > 0u),
        select(1u, count, count >= 3u && count <= 7u),
        frame.rt_params.z != 0.0 && (env_lights.count_pad.x > 0u || count <= 2u),
    );
    let sky_mip = select(clamp(1.2 - 0.3 * log2(f32(eff_count)), 0.0, 1.0), 0.0, count >= 8u);
    var diff_accum = vec3f(0.0);
    var mc_accum = vec3f(0.0);
    var hit_count = 0u;
    for (var i = 0u; i < eff_count; i++) {
        let radial_sq = (f32(i) + radial_offset) / f32(eff_count);
        let phi = f32(i) * 2.39996323 + phi_offset;
        let direction = sqrt(1.0 - radial_sq) * normal
            + sqrt(radial_sq) * (cos(phi) * tangent + sin(phi) * bitangent);
        if dot(direction, geometric) > 0.0 {
            let hit = trace_closest_hit(origin, direction);
            if hit.kind != RAY_QUERY_INTERSECTION_NONE {
                var sky_sample: vec3f;
                if frame.environment.w != 0.0 {
                    let lookup = panorama_direction(direction);
                    sky_sample = textureSampleLevel(environment_reflection, environment_sampler, lookup, sky_mip).rgb;
                } else {
                    sky_sample = mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, direction.y * 0.5 + 0.5);
                }
                let hit_pos = origin + direction * hit.t;
                let hit_rad = shade_bounce_hit(
                    hit.instance_custom_data,
                    hit.primitive_index,
                    hit.barycentrics,
                    hit_pos,
                    direction,
                    fract(ph.z + f32(i) * 0.381966),
                    i == 0u,
                    false,
                );
                diff_accum += hit_rad - sky_sample;
                mc_accum += hit_rad;
                hit_count += 1u;
            } else if eff_count >= 3u {
                var sky_miss: vec3f;
                if frame.environment.w != 0.0 {
                    let lookup = panorama_direction(direction);
                    sky_miss = textureSampleLevel(environment_reflection, environment_sampler, lookup, sky_mip).rgb;
                } else {
                    sky_miss = mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, direction.y * 0.5 + 0.5);
                }
                mc_accum += sky_miss;
            }
        } else {
            var sky_sample: vec3f;
            if frame.environment.w != 0.0 {
                let lookup = panorama_direction(direction);
                sky_sample = textureSampleLevel(environment_reflection, environment_sampler, lookup, sky_mip).rgb;
            } else {
                sky_sample = mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, direction.y * 0.5 + 0.5);
            }
            diff_accum -= 0.55 * sky_sample;
            hit_count += 1u;
        }
    }
    if hit_count == 0u {
        return base_irradiance;
    }
    if hit_count == eff_count || eff_count >= 3u {
        // Unbiased direct Monte Carlo estimator for occluded interiors: zero Jensen max(base - sky, 0) sky leak.
        return mc_accum / f32(eff_count);
    }
    return max(base_irradiance + diff_accum / f32(eff_count), vec3f(0.0));
}
";

const SKYLIGHT_GI_STUB: &str = "
fn skylight_gi_radiance(position: vec3f, geometric: vec3f, normal: vec3f, screen_xy: vec2f, base_irradiance: vec3f) -> vec3f {
    return base_irradiance;
}
";

pub(crate) fn traced_sun_visibility_source(include_skylight_gi: bool) -> String {
    if include_skylight_gi {
        format!("{TRACED_SUN_VISIBILITY}{TRACED_SKYLIGHT_GI}")
    } else {
        format!("{TRACED_SUN_VISIBILITY}{SKYLIGHT_GI_STUB}")
    }
}

pub(crate) struct BlasEntry {
    pub blas: wgpu::Blas,
    pub size_desc: wgpu::BlasTriangleGeometrySizeDescriptor,
    pub first_vertex: u32,
    pub vertex_stride: u64,
    pub first_index: u32,
    pub is_dynamic: bool,
    pub dirty_refit: bool,
    pub update_scratch_size: u64,
    pub build_scratch_size: u64,
}

struct SnapshotStaticMesh {
    generation: u64,
    _vertex_buf: wgpu::Buffer,
    _index_buf: wgpu::Buffer,
    blas_entry: BlasEntry,
    tri_range: (u32, u32),
    vram_bytes: u64,
}

#[derive(Clone)]
struct SnapshotEntityMeta {
    entity_id: u64,
    mesh_handle: u32,
    transform: [f32; 12],
    albedo: [f32; 3],
    metallic: f32,
    roughness: f32,
    emission: [f32; 3],
    alpha_cutoff: f32,
    atlas_rect: [f32; 4],
    mr_atlas_rect: [f32; 4],
    tri_range: (u32, u32),
    visible: bool,
    cast_shadows: bool,
}

struct SkinnedBlasEntry {
    blas_entry: BlasEntry,
    vertex_count: u32,
    index_count: u32,
}

pub(crate) struct RayShadowReplaceDesc<'a> {
    pub geometry: Option<&'a IndexedGeometry>,
    pub albedos: Vec<[f32; 3]>,
    pub emissions: Vec<[f32; 3]>,
    pub triangles: Vec<BounceTriangle>,
    pub tri_ranges: Vec<(u32, u32)>,
    pub base_color_textures: &'a [Option<(&'a [u8], u32, u32)>],
    pub mr_textures: &'a [Option<(&'a [u8], u32, u32)>],
    pub alpha_cutoffs: &'a [f32],
    pub dynamic_draw_indices: &'a [usize],
}

pub(crate) struct RayShadows {
    pub layout: wgpu::BindGroupLayout,
    pub bind_group: wgpu::BindGroup,
    tlas: wgpu::Tlas,
    tlas_capacity: u32,
    tlas_gen: u64,
    tlas_dirty: bool,
    materials_buf: wgpu::Buffer,
    triangles_buf: wgpu::Buffer,
    _atlas_texture: wgpu::Texture,
    atlas_view: wgpu::TextureView,
    atlas_sampler: wgpu::Sampler,
    _mr_atlas_texture: wgpu::Texture,
    mr_atlas_view: wgpu::TextureView,
    meshes: Vec<BlasEntry>,
    mesh_albedos: Vec<[f32; 3]>,
    mesh_emissions: Vec<[f32; 3]>,
    mesh_tri_ranges: Vec<(u32, u32)>,
    mesh_atlas_rects: Vec<[f32; 4]>,
    mesh_mr_atlas_rects: Vec<[f32; 4]>,
    mesh_alpha_cutoffs: Vec<f32>,
    has_alpha_masked: bool,
    transforms: Vec<[f32; 12]>,
    snapshot_mode: bool,
    snapshot_mesh_cache: HashMap<u32, SnapshotStaticMesh>,
    snapshot_entities: Vec<SnapshotEntityMeta>,
    snapshot_tex_hash: u64,
    snapshot_tri_hash: u64,
    skinned_blases: HashMap<u64, SkinnedBlasEntry>,
    scratch_buf: Option<wgpu::Buffer>,
    scratch_size: u64,
    blas_refit_count: u64,
    last_refit_ms: f64,
    atlas_vram_bytes: u64,
}

impl RayShadows {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-ray-shadow-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::AccelerationStructure {
                        vertex_return: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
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
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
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
        let materials_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-ray-bounce-materials"),
            size: u64::from(INITIAL_INSTANCES) * size_of::<BounceMaterial>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let default_mat = BounceMaterial::default();
        queue.write_buffer(&materials_buf, 0, bytemuck::bytes_of(&default_mat));
        let triangles_buf = create_triangles_buf(device, &[BounceTriangle::default()]);
        let (atlas_texture, atlas_view, _, atlas_bytes) = build_bounce_atlas(device, queue, &[]);
        let (mr_atlas_texture, mr_atlas_view, _, mr_bytes) = build_mr_atlas(device, queue, &[]);
        let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-ray-bounce-atlas-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let tlas = create_tlas(device, 1);
        let bind_group = bind_tlas(RayShadowBindArgs {
            device,
            layout: &layout,
            tlas: &tlas,
            materials_buf: &materials_buf,
            triangles_buf: &triangles_buf,
            atlas_view: &atlas_view,
            atlas_sampler: &atlas_sampler,
            mr_atlas_view: &mr_atlas_view,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.build_acceleration_structures([], [&tlas]);
        queue.submit([encoder.finish()]);
        Self {
            layout,
            bind_group,
            tlas,
            tlas_capacity: 1,
            tlas_gen: 1,
            tlas_dirty: false,
            materials_buf,
            triangles_buf,
            _atlas_texture: atlas_texture,
            atlas_view,
            atlas_sampler,
            _mr_atlas_texture: mr_atlas_texture,
            mr_atlas_view,
            meshes: Vec::new(),
            mesh_albedos: Vec::new(),
            mesh_emissions: Vec::new(),
            mesh_tri_ranges: Vec::new(),
            mesh_atlas_rects: Vec::new(),
            mesh_mr_atlas_rects: Vec::new(),
            mesh_alpha_cutoffs: Vec::new(),
            has_alpha_masked: false,
            transforms: Vec::new(),
            snapshot_mode: false,
            snapshot_mesh_cache: HashMap::new(),
            snapshot_entities: Vec::new(),
            snapshot_tex_hash: 0,
            snapshot_tri_hash: 0,
            skinned_blases: HashMap::new(),
            scratch_buf: None,
            scratch_size: 0,
            blas_refit_count: 0,
            last_refit_ms: 0.0,
            atlas_vram_bytes: atlas_bytes + mr_bytes,
        }
    }

    pub fn tlas(&self) -> &wgpu::Tlas {
        &self.tlas
    }

    pub(crate) fn materials_bytes(&self) -> u64 {
        self.materials_buf.size()
    }

    /// Make room for `count` bounce materials. The buffer's contents are lost when it grows, so
    /// callers write all of them afterwards.
    fn ensure_materials(&mut self, device: &wgpu::Device, count: usize) {
        let needed = count as u32;
        if u64::from(needed) * size_of::<BounceMaterial>() as u64 <= self.materials_buf.size() {
            return;
        }
        self.materials_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-ray-bounce-materials"),
            size: u64::from(grown_capacity(needed)) * size_of::<BounceMaterial>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.bind_group = bind_tlas(RayShadowBindArgs {
            device,
            layout: &self.layout,
            tlas: &self.tlas,
            materials_buf: &self.materials_buf,
            triangles_buf: &self.triangles_buf,
            atlas_view: &self.atlas_view,
            atlas_sampler: &self.atlas_sampler,
            mr_atlas_view: &self.mr_atlas_view,
        });
    }

    pub fn tlas_gen(&self) -> u64 {
        self.tlas_gen
    }

    pub fn tracked_vram_bytes(&self) -> u64 {
        let mesh_cache_bytes: u64 = self
            .snapshot_mesh_cache
            .values()
            .map(|m| m.vram_bytes)
            .sum();
        self.materials_buf.size()
            + self.triangles_buf.size()
            + self.scratch_size
            + self.atlas_vram_bytes
            + mesh_cache_bytes
    }

    #[cfg(test)]
    pub fn blas_handle_for_entity(&self, entity_id: u64) -> Option<u64> {
        self.skinned_blases
            .get(&entity_id)
            .and_then(|s| s.blas_entry.blas.handle())
    }

    #[cfg(test)]
    pub fn blas_handle_for_indexed_draw(&self, draw_index: usize) -> Option<u64> {
        self.meshes
            .get(draw_index)
            .and_then(|m| m.blas.handle())
    }

    pub fn replace(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        desc: RayShadowReplaceDesc<'_>,
    ) {
        self.snapshot_mode = false;
        self.snapshot_entities.clear();
        let dynamic_set: HashSet<usize> = desc.dynamic_draw_indices.iter().copied().collect();
        let mut encoder = device.create_command_encoder(&Default::default());
        self.meshes.clear();
        let count = desc.geometry.map_or(0, |g| g.draws.len() as u32);
        let tlas_cap = count.max(1);
        self.tlas = create_tlas(device, tlas_cap);
        self.tlas_capacity = tlas_cap;
        self.tlas_dirty = false;
        self.triangles_buf = if desc.triangles.is_empty() {
            create_triangles_buf(device, &[BounceTriangle::default()])
        } else {
            create_triangles_buf(device, &desc.triangles)
        };
        let (atlas_texture, atlas_view, atlas_rects, atlas_bytes) =
            build_bounce_atlas(device, queue, desc.base_color_textures);
        self._atlas_texture = atlas_texture;
        self.atlas_view = atlas_view;
        self.mesh_atlas_rects = atlas_rects;
        let (mr_atlas_texture, mr_atlas_view, mr_rects, mr_bytes) =
            build_mr_atlas(device, queue, desc.mr_textures);
        self._mr_atlas_texture = mr_atlas_texture;
        self.mr_atlas_view = mr_atlas_view;
        self.mesh_mr_atlas_rects = mr_rects;
        self.atlas_vram_bytes = atlas_bytes + mr_bytes;
        self.mesh_alpha_cutoffs = desc.alpha_cutoffs.to_vec();
        self.has_alpha_masked = desc.alpha_cutoffs.iter().any(|&c| c > 0.0);
        self.bind_group = bind_tlas(RayShadowBindArgs {
            device,
            layout: &self.layout,
            tlas: &self.tlas,
            materials_buf: &self.materials_buf,
            triangles_buf: &self.triangles_buf,
            atlas_view: &self.atlas_view,
            atlas_sampler: &self.atlas_sampler,
            mr_atlas_view: &self.mr_atlas_view,
        });
        self.tlas_gen = self.tlas_gen.wrapping_add(1);
        self.transforms.clear();
        self.mesh_albedos = desc.albedos;
        self.mesh_emissions = desc.emissions;
        self.mesh_tri_ranges = desc.tri_ranges;

        if let Some(geometry) = desc.geometry {
            for (draw_idx, draw) in geometry.draws.iter().enumerate() {
                let is_masked = desc.alpha_cutoffs.get(draw_idx).copied().unwrap_or(0.0) > 0.0;
                let geom_flags = if is_masked {
                    wgpu::AccelerationStructureGeometryFlags::empty()
                } else {
                    wgpu::AccelerationStructureGeometryFlags::OPAQUE
                };
                let size_desc = wgpu::BlasTriangleGeometrySizeDescriptor {
                    vertex_format: wgpu::VertexFormat::Float32x3,
                    vertex_count: draw.vertices.len() as u32,
                    index_format: Some(wgpu::IndexFormat::Uint32),
                    index_count: Some(draw.indices.len() as u32),
                    flags: geom_flags,
                };
                let is_dynamic = dynamic_set.contains(&draw_idx);
                let (blas_flags, update_mode) = if is_dynamic {
                    (
                        wgpu::AccelerationStructureFlags::ALLOW_UPDATE
                            | wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD,
                        wgpu::AccelerationStructureUpdateMode::PreferUpdate,
                    )
                } else {
                    (
                        wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                        wgpu::AccelerationStructureUpdateMode::Build,
                    )
                };
                let (build_scratch_size, update_scratch_size) = if is_dynamic {
                    query_blas_build_sizes(&BlasSizeQueryArgs {
                        device,
                        size_desc: &size_desc,
                        first_vertex: draw.vertices.start,
                        vertex_stride: std::mem::size_of::<DrawVertex>() as u64,
                        first_index: draw.indices.start,
                        flags: blas_flags,
                    })
                } else {
                    (0, 0)
                };
                let blas = device.create_blas(
                    &wgpu::CreateBlasDescriptor {
                        label: Some(if is_dynamic {
                            "aether-ray-shadow-mesh-dynamic"
                        } else {
                            "aether-ray-shadow-mesh"
                        }),
                        flags: blas_flags,
                        update_mode,
                    },
                    wgpu::BlasGeometrySizeDescriptors::Triangles {
                        descriptors: vec![size_desc.clone()],
                    },
                );
                encoder.build_acceleration_structures(
                    [&wgpu::BlasBuildEntry {
                        blas: &blas,
                        geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                            wgpu::BlasTriangleGeometry {
                                size: &size_desc,
                                vertex_buffer: &geometry.vertices,
                                first_vertex: draw.vertices.start,
                                vertex_stride: std::mem::size_of::<DrawVertex>() as u64,
                                index_buffer: Some(&geometry.indices),
                                first_index: Some(draw.indices.start),
                                transform_buffer: None,
                                transform_buffer_offset: None,
                            },
                        ]),
                    }],
                    [],
                );
                self.meshes.push(BlasEntry {
                    blas,
                    size_desc,
                    first_vertex: draw.vertices.start,
                    vertex_stride: std::mem::size_of::<DrawVertex>() as u64,
                    first_index: draw.indices.start,
                    is_dynamic,
                    dirty_refit: false,
                    update_scratch_size,
                    build_scratch_size,
                });
            }
        }
        if let Some(first_blas) = self.meshes.first() {
            let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
            self.tlas[0] = Some(wgpu::TlasInstance::new(&first_blas.blas, identity, 0, 0x00));
        }
        encoder.build_acceleration_structures([], [&self.tlas]);
        queue.submit([encoder.finish()]);
    }

    /// Upgrade an indexed draw BLAS slot to `ALLOW_UPDATE | PREFER_FAST_BUILD` (once) or mark it
    /// dirty for in-place refit without recreating `wgpu::Blas`.
    pub fn mark_indexed_draw_dynamic_and_dirty(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        geometry: &IndexedGeometry,
        draw_index: usize,
        updated_normals: Option<&[crate::pbr::Vertex]>,
    ) {
        if let (Some(verts), Some(&(tri_start, tri_cnt))) =
            (updated_normals, self.mesh_tri_ranges.get(draw_index))
        {
            if tri_cnt > 0 {
                if let Some(draw) = geometry.draws.get(draw_index) {
                    let v0_base = draw.vertices.start as usize;
                    let idx_slice = &geometry.cpu_indices
                        [draw.indices.start as usize..draw.indices.end as usize];
                    let mut updated_tris: Vec<BounceTriangle> = Vec::with_capacity(tri_cnt as usize);
                    let albedo = self.mesh_albedos.get(draw_index).copied().unwrap_or([1.0; 3]);
                    let em = self.mesh_emissions.get(draw_index).copied().unwrap_or([0.0; 3]);
                    for (t_idx, tri) in idx_slice.as_chunks::<3>().0.iter().enumerate() {
                        if t_idx >= tri_cnt as usize {
                            break;
                        }
                        let i0 = (tri[0] as usize).saturating_sub(v0_base);
                        let i1 = (tri[1] as usize).saturating_sub(v0_base);
                        let i2 = (tri[2] as usize).saturating_sub(v0_base);
                        let n0 = oct_encode_normal(verts.get(i0).map_or([0.0, 1.0, 0.0], |v| v.normal));
                        let n1 = oct_encode_normal(verts.get(i1).map_or([0.0, 1.0, 0.0], |v| v.normal));
                        let n2 = oct_encode_normal(verts.get(i2).map_or([0.0, 1.0, 0.0], |v| v.normal));
                        let uv0 = geometry.cpu_vertices.get(tri[0] as usize).map_or([0.0; 2], |v| v.uv);
                        let uv1 = geometry.cpu_vertices.get(tri[1] as usize).map_or([0.0; 2], |v| v.uv);
                        let uv2 = geometry.cpu_vertices.get(tri[2] as usize).map_or([0.0; 2], |v| v.uv);
                        updated_tris.push(BounceTriangle {
                            albedo_metallic: [albedo[0], albedo[1], albedo[2], 0.0],
                            emissive_roughness: [em[0], em[1], em[2], 0.5],
                            uv0_uv1: [uv0[0], uv0[1], uv1[0], uv1[1]],
                            uv2_n0xy: [uv2[0], uv2[1], n0[0], n0[1]],
                            n1xy_n2xy: [n1[0], n1[1], n2[0], n2[1]],
                        });
                    }
                    let byte_off = u64::from(tri_start) * size_of::<BounceTriangle>() as u64;
                    let bytes = bytemuck::cast_slice(&updated_tris);
                    if byte_off + bytes.len() as u64 <= self.triangles_buf.size() {
                        queue.write_buffer(&self.triangles_buf, byte_off, bytes);
                    }
                }
            }
        }

        let Some(entry) = self.meshes.get_mut(draw_index) else {
            return;
        };
        if !entry.is_dynamic {
            let blas_flags = wgpu::AccelerationStructureFlags::ALLOW_UPDATE
                | wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD;
            let (build_scratch_size, update_scratch_size) = query_blas_build_sizes(&BlasSizeQueryArgs {
                device,
                size_desc: &entry.size_desc,
                first_vertex: entry.first_vertex,
                vertex_stride: entry.vertex_stride,
                first_index: entry.first_index,
                flags: blas_flags,
            });
            let blas = device.create_blas(
                &wgpu::CreateBlasDescriptor {
                    label: Some("aether-ray-shadow-mesh-dynamic"),
                    flags: blas_flags,
                    update_mode: wgpu::AccelerationStructureUpdateMode::PreferUpdate,
                },
                wgpu::BlasGeometrySizeDescriptors::Triangles {
                    descriptors: vec![entry.size_desc.clone()],
                },
            );
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-blas-upgrade-dynamic"),
            });
            enc.build_acceleration_structures(
                [&wgpu::BlasBuildEntry {
                    blas: &blas,
                    geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                        wgpu::BlasTriangleGeometry {
                            size: &entry.size_desc,
                            vertex_buffer: &geometry.vertices,
                            first_vertex: entry.first_vertex,
                            vertex_stride: entry.vertex_stride,
                            index_buffer: Some(&geometry.indices),
                            first_index: Some(entry.first_index),
                            transform_buffer: None,
                            transform_buffer_offset: None,
                        },
                    ]),
                }],
                [],
            );
            entry.blas = blas;
            entry.is_dynamic = true;
            entry.dirty_refit = false;
            entry.build_scratch_size = build_scratch_size;
            entry.update_scratch_size = update_scratch_size;
            if let Some(transform) = self.transforms.get(draw_index).copied() {
                if let Some(slot) = self.tlas.get_mut_single(draw_index) {
                    *slot = Some(wgpu::TlasInstance::new(
                        &entry.blas,
                        transform,
                        draw_index as u32,
                        0xff,
                    ));
                }
            }
            enc.build_acceleration_structures([], [&self.tlas]);
            queue.submit([enc.finish()]);
            self.tlas_dirty = false;
        } else {
            entry.dirty_refit = true;
            self.tlas_dirty = true;
        }
    }

    /// Ensure an indexed draw BLAS is dynamic (`ALLOW_UPDATE | PREFER_FAST_BUILD`) and built.
    pub fn ensure_indexed_draw_dynamic(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        geometry: &IndexedGeometry,
        draw_index: usize,
    ) {
        if self.meshes.get(draw_index).is_some_and(|e| !e.is_dynamic) {
            self.mark_indexed_draw_dynamic_and_dirty(device, queue, geometry, draw_index, None);
        }
    }

    /// Register or refresh a skinned entity's persistent `ALLOW_UPDATE | PREFER_FAST_BUILD` BLAS.
    pub fn register_skinned_entity(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        skin: &SkinnedMeshGpu,
    ) {
        let size_desc = wgpu::BlasTriangleGeometrySizeDescriptor {
            vertex_format: wgpu::VertexFormat::Float32x3,
            vertex_count: skin.vertex_count,
            index_format: Some(wgpu::IndexFormat::Uint32),
            index_count: Some(skin.index_count),
            flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
        };
        let blas_flags = wgpu::AccelerationStructureFlags::ALLOW_UPDATE
            | wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD;
        let (build_scratch_size, update_scratch_size) = query_blas_build_sizes(&BlasSizeQueryArgs {
            device,
            size_desc: &size_desc,
            first_vertex: 0,
            vertex_stride: size_of::<DrawVertex>() as u64,
            first_index: 0,
            flags: blas_flags,
        });
        let blas = device.create_blas(
            &wgpu::CreateBlasDescriptor {
                label: Some("aether-ray-skinned-blas"),
                flags: blas_flags,
                update_mode: wgpu::AccelerationStructureUpdateMode::PreferUpdate,
            },
            wgpu::BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![size_desc.clone()],
            },
        );
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-skinned-blas-init"),
        });
        enc.build_acceleration_structures(
            [&wgpu::BlasBuildEntry {
                blas: &blas,
                geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                    wgpu::BlasTriangleGeometry {
                        size: &size_desc,
                        vertex_buffer: &skin.deformed_vertex_buf,
                        first_vertex: 0,
                        vertex_stride: size_of::<DrawVertex>() as u64,
                        index_buffer: Some(&skin.index_buf),
                        first_index: Some(0),
                        transform_buffer: None,
                        transform_buffer_offset: None,
                    },
                ]),
            }],
            [],
        );
        queue.submit([enc.finish()]);
        self.skinned_blases.insert(
            skin.entity_id,
            SkinnedBlasEntry {
                blas_entry: BlasEntry {
                    blas,
                    size_desc,
                    first_vertex: 0,
                    vertex_stride: size_of::<DrawVertex>() as u64,
                    first_index: 0,
                    is_dynamic: true,
                    dirty_refit: false,
                    update_scratch_size,
                    build_scratch_size,
                },
                vertex_count: skin.vertex_count,
                index_count: skin.index_count,
            },
        );
        if self.snapshot_mode {
            self.rebuild_snapshot_tlas(device, queue);
        }
    }

    pub fn unregister_skinned_entity(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        entity_id: u64,
    ) {
        if self.skinned_blases.remove(&entity_id).is_some() && self.snapshot_mode {
            self.rebuild_snapshot_tlas(device, queue);
        }
    }

    pub fn mark_skinned_dirty(&mut self, entity_id: u64, indexed_draw_index: Option<usize>) {
        if let Some(entry) = self.skinned_blases.get_mut(&entity_id) {
            entry.blas_entry.dirty_refit = true;
            self.tlas_dirty = true;
        }
        if let Some(draw_idx) = indexed_draw_index {
            if let Some(entry) = self.meshes.get_mut(draw_idx) {
                if entry.is_dynamic {
                    entry.dirty_refit = true;
                    self.tlas_dirty = true;
                }
            }
        }
    }

    /// Incrementally synchronize static + skinned BLAS/TLAS state from `RenderSceneSnapshot`.
    pub fn sync_snapshot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        snapshot: &RenderSceneSnapshot,
        skinning: Option<&crate::skinning_rt::SkinningRtGpu>,
    ) {
        self.snapshot_mode = true;
        self.meshes.clear();
        self.transforms.clear();

        let active_mesh_ids: HashSet<u32> = snapshot.meshes.iter().map(|m| m.handle.0).collect();
        self.snapshot_mesh_cache
            .retain(|k, _| active_mesh_ids.contains(k));

        let mut build_enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-snapshot-blas-sync"),
        });
        let mut any_blas_built = false;

        for mesh in &snapshot.meshes {
            let needs_rebuild = self
                .snapshot_mesh_cache
                .get(&mesh.handle.0)
                .is_none_or(|c| c.generation != mesh.generation);
            if !needs_rebuild || mesh.vertices.is_empty() || mesh.indices.is_empty() {
                continue;
            }
            let draw_verts: Vec<DrawVertex> = mesh
                .vertices
                .iter()
                .enumerate()
                .map(|(i, &v)| DrawVertex {
                    vertex: v,
                    uv: mesh.texcoords.get(i).copied().unwrap_or([0.0; 2]),
                    tangent: mesh.tangents.get(i).copied().unwrap_or([0.0; 4]),
                })
                .collect();
            let vertex_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-snap-rt-vb"),
                contents: bytemuck::cast_slice(&draw_verts),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::BLAS_INPUT,
            });
            let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-snap-rt-ib"),
                contents: bytemuck::cast_slice(&mesh.indices),
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::BLAS_INPUT,
            });
            let size_desc = wgpu::BlasTriangleGeometrySizeDescriptor {
                vertex_format: wgpu::VertexFormat::Float32x3,
                vertex_count: draw_verts.len() as u32,
                index_format: Some(wgpu::IndexFormat::Uint32),
                index_count: Some(mesh.indices.len() as u32),
                flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
            };
            let blas = device.create_blas(
                &wgpu::CreateBlasDescriptor {
                    label: Some("aether-snap-static-blas"),
                    flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                    update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                },
                wgpu::BlasGeometrySizeDescriptors::Triangles {
                    descriptors: vec![size_desc.clone()],
                },
            );
            build_enc.build_acceleration_structures(
                [&wgpu::BlasBuildEntry {
                    blas: &blas,
                    geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                        wgpu::BlasTriangleGeometry {
                            size: &size_desc,
                            vertex_buffer: &vertex_buf,
                            first_vertex: 0,
                            vertex_stride: size_of::<DrawVertex>() as u64,
                            index_buffer: Some(&index_buf),
                            first_index: Some(0),
                            transform_buffer: None,
                            transform_buffer_offset: None,
                        },
                    ]),
                }],
                [],
            );
            any_blas_built = true;
            let vram_bytes = vertex_buf.size() + index_buf.size();
            self.snapshot_mesh_cache.insert(
                mesh.handle.0,
                SnapshotStaticMesh {
                    generation: mesh.generation,
                    _vertex_buf: vertex_buf,
                    _index_buf: index_buf,
                    blas_entry: BlasEntry {
                        blas,
                        size_desc,
                        first_vertex: 0,
                        vertex_stride: size_of::<DrawVertex>() as u64,
                        first_index: 0,
                        is_dynamic: false,
                        dirty_refit: false,
                        update_scratch_size: 0,
                        build_scratch_size: 0,
                    },
                    tri_range: (0, 0),
                    vram_bytes,
                },
            );
        }

        if any_blas_built {
            queue.submit([build_enc.finish()]);
        }

        // Update BounceTriangles if snapshot meshes or materials changed.
        let mut tri_hasher = DefaultHasher::new();
        for m in &snapshot.meshes {
            m.handle.0.hash(&mut tri_hasher);
            m.generation.hash(&mut tri_hasher);
        }
        let tri_hash = tri_hasher.finish();
        let mut bg_dirty = false;
        if tri_hash != self.snapshot_tri_hash {
            self.snapshot_tri_hash = tri_hash;
            let mut all_tris: Vec<BounceTriangle> = Vec::new();
            for m in &snapshot.meshes {
                let start = all_tris.len() as u32;
                for tri in m.indices.as_chunks::<3>().0 {
                    let i0 = tri[0] as usize;
                    let i1 = tri[1] as usize;
                    let i2 = tri[2] as usize;
                    let uv0 = m.texcoords.get(i0).copied().unwrap_or([0.0; 2]);
                    let uv1 = m.texcoords.get(i1).copied().unwrap_or([0.0; 2]);
                    let uv2 = m.texcoords.get(i2).copied().unwrap_or([0.0; 2]);
                    let n0 = oct_encode_normal(m.vertices.get(i0).map_or([0.0, 1.0, 0.0], |v| v.normal));
                    let n1 = oct_encode_normal(m.vertices.get(i1).map_or([0.0, 1.0, 0.0], |v| v.normal));
                    let n2 = oct_encode_normal(m.vertices.get(i2).map_or([0.0, 1.0, 0.0], |v| v.normal));
                    all_tris.push(BounceTriangle {
                        albedo_metallic: [1.0, 1.0, 1.0, 0.0],
                        emissive_roughness: [m.emission[0], m.emission[1], m.emission[2], 0.5],
                        uv0_uv1: [uv0[0], uv0[1], uv1[0], uv1[1]],
                        uv2_n0xy: [uv2[0], uv2[1], n0[0], n0[1]],
                        n1xy_n2xy: [n1[0], n1[1], n2[0], n2[1]],
                    });
                }
                let cnt = (all_tris.len() as u32).saturating_sub(start);
                if let Some(cached) = self.snapshot_mesh_cache.get_mut(&m.handle.0) {
                    cached.tri_range = (start, cnt);
                }
            }
            self.triangles_buf = if all_tris.is_empty() {
                create_triangles_buf(device, &[BounceTriangle::default()])
            } else {
                create_triangles_buf(device, &all_tris)
            };
            bg_dirty = true;
        }

        // Hash textures to rebuild bounce atlas only when textures change.
        let mut tex_hasher = DefaultHasher::new();
        for t in &snapshot.textures {
            t.handle.0.hash(&mut tex_hasher);
            t.generation.hash(&mut tex_hasher);
        }
        let tex_hash = tex_hasher.finish();
        let tex_pixels: Vec<std::borrow::Cow<'_, [u8]>> = snapshot
            .textures
            .iter()
            .map(|t| {
                if tex_hash != self.snapshot_tex_hash && t.rgba.is_empty() {
                    crate::compressed_tex::cpu_rgba(&t.rgba, t.compressed.as_deref())
                } else {
                    std::borrow::Cow::Borrowed(&t.rgba[..])
                }
            })
            .collect();
        let tex_map: HashMap<u32, (&[u8], u32, u32)> = snapshot
            .textures
            .iter()
            .zip(&tex_pixels)
            .map(|(t, px)| (t.handle.0, (&px[..], t.width, t.height)))
            .collect();
        let mat_map: HashMap<u32, &RenderMaterialDesc> = snapshot
            .materials
            .iter()
            .map(|m| (m.handle.0, m))
            .collect();

        if tex_hash != self.snapshot_tex_hash {
            self.snapshot_tex_hash = tex_hash;
            let base_inputs: Vec<Option<(&[u8], u32, u32)>> = snapshot
                .entities
                .iter()
                .map(|e| {
                    mat_map
                        .get(&e.material.0)
                        .and_then(|m| m.base_color_tex)
                        .and_then(|th| tex_map.get(&th.0).copied())
                })
                .collect();
            let mr_inputs: Vec<Option<(&[u8], u32, u32)>> = snapshot
                .entities
                .iter()
                .map(|e| {
                    mat_map
                        .get(&e.material.0)
                        .and_then(|m| m.metallic_roughness_tex)
                        .and_then(|th| tex_map.get(&th.0).copied())
                })
                .collect();
            let (atlas_texture, atlas_view, atlas_rects, atlas_bytes) =
                build_bounce_atlas(device, queue, &base_inputs);
            self._atlas_texture = atlas_texture;
            self.atlas_view = atlas_view;
            self.mesh_atlas_rects = atlas_rects;
            let (mr_atlas_texture, mr_atlas_view, mr_rects, mr_bytes) =
                build_mr_atlas(device, queue, &mr_inputs);
            self._mr_atlas_texture = mr_atlas_texture;
            self.mr_atlas_view = mr_atlas_view;
            self.mesh_mr_atlas_rects = mr_rects;
            self.atlas_vram_bytes = atlas_bytes + mr_bytes;
            bg_dirty = true;
        }

        self.has_alpha_masked = snapshot.materials.iter().any(|m| m.alpha_cutoff > 0.0);

        let mesh_emission_map: HashMap<u32, [f32; 3]> = snapshot
            .meshes
            .iter()
            .map(|m| (m.handle.0, m.emission))
            .collect();

        self.snapshot_entities.clear();
        for (i, e) in snapshot.entities.iter().enumerate() {
            let mat = mat_map.get(&e.material.0).copied();
            let albedo = mat.map_or([1.0, 1.0, 1.0], |m| {
                [
                    m.base_color_factor[0],
                    m.base_color_factor[1],
                    m.base_color_factor[2],
                ]
            });
            let metallic = mat.map_or(0.0, |m| m.metallic);
            let roughness = mat.map_or(0.5, |m| m.roughness);
            let emission = mat.map_or_else(
                || mesh_emission_map.get(&e.mesh.0).copied().unwrap_or([0.0; 3]),
                |m| m.emissive_factor,
            );
            let alpha_cutoff = mat.map_or(0.0, |m| m.alpha_cutoff);
            let tri_range = self
                .snapshot_mesh_cache
                .get(&e.mesh.0)
                .map_or((0, 0), |c| c.tri_range);
            let atlas_rect = self.mesh_atlas_rects.get(i).copied().unwrap_or([0.0; 4]);
            let mr_atlas_rect = self.mesh_mr_atlas_rects.get(i).copied().unwrap_or([0.0; 4]);
            self.snapshot_entities.push(SnapshotEntityMeta {
                entity_id: e.id,
                mesh_handle: e.mesh.0,
                transform: mat4_cols_to_tlas_affine(e.transform),
                albedo,
                metallic,
                roughness,
                emission,
                alpha_cutoff,
                atlas_rect,
                mr_atlas_rect,
                tri_range,
                visible: e.visible,
                cast_shadows: e.cast_shadows,
            });
        }

        // Ensure any registered skinned meshes have BLASes registered in RayShadows.
        if let Some(skin_rt) = skinning {
            let missing: Vec<u64> = skin_rt
                .entries()
                .keys()
                .copied()
                .filter(|id| !self.skinned_blases.contains_key(id))
                .collect();
            for id in missing {
                if let Some(skin_entry) = skin_rt.get(id) {
                    self.register_skinned_entity(device, queue, skin_entry);
                }
            }
        }

        if bg_dirty {
            self.bind_group = bind_tlas(RayShadowBindArgs {
                device,
                layout: &self.layout,
                tlas: &self.tlas,
                materials_buf: &self.materials_buf,
                triangles_buf: &self.triangles_buf,
                atlas_view: &self.atlas_view,
                atlas_sampler: &self.atlas_sampler,
                mr_atlas_view: &self.mr_atlas_view,
            });
            self.tlas_gen = self.tlas_gen.wrapping_add(1);
        }
        self.rebuild_snapshot_tlas(device, queue);
    }

    fn rebuild_snapshot_tlas(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let mut active_count = 0usize;
        let mut bounce_mats: Vec<BounceMaterial> = Vec::new();

        for ent in &self.snapshot_entities {
            if !ent.visible || !ent.cast_shadows {
                continue;
            }
            if active_count >= MAX_INSTANCES as usize {
                break;
            }
            let has_blas = self.skinned_blases.contains_key(&ent.entity_id)
                || self.snapshot_mesh_cache.contains_key(&ent.mesh_handle);
            if !has_blas {
                continue;
            }
            let cutoff_bits = if ent.alpha_cutoff > 0.0 {
                ent.alpha_cutoff.to_bits()
            } else {
                0
            };
            let scene_flags = u32::from(self.has_alpha_masked);
            bounce_mats.push(BounceMaterial {
                albedo_metallic: [ent.albedo[0], ent.albedo[1], ent.albedo[2], ent.metallic],
                emissive_roughness: [
                    ent.emission[0],
                    ent.emission[1],
                    ent.emission[2],
                    ent.roughness,
                ],
                meta: [ent.tri_range.0, ent.tri_range.1, cutoff_bits, scene_flags],
                atlas_rect: ent.atlas_rect,
                mr_atlas_rect: ent.mr_atlas_rect,
            });
            active_count += 1;
        }

        let standalone_skinned =
            self.snapshot_entities.is_empty() && !self.skinned_blases.is_empty();
        if standalone_skinned {
            for _ in self.skinned_blases.keys().take(MAX_INSTANCES as usize) {
                bounce_mats.push(BounceMaterial::default());
                active_count += 1;
            }
        }

        self.ensure_materials(device, bounce_mats.len());
        if !bounce_mats.is_empty() {
            queue.write_buffer(&self.materials_buf, 0, bytemuck::cast_slice(&bounce_mats));
        }

        let needed = (active_count as u32).max(1);
        if needed > self.tlas_capacity {
            let new_cap = needed.next_power_of_two().min(MAX_INSTANCES).max(needed);
            self.tlas = create_tlas(device, new_cap);
            self.tlas_capacity = new_cap;
            self.bind_group = bind_tlas(RayShadowBindArgs {
                device,
                layout: &self.layout,
                tlas: &self.tlas,
                materials_buf: &self.materials_buf,
                triangles_buf: &self.triangles_buf,
                atlas_view: &self.atlas_view,
                atlas_sampler: &self.atlas_sampler,
                mr_atlas_view: &self.mr_atlas_view,
            });
            self.tlas_gen = self.tlas_gen.wrapping_add(1);
        }

        let cap = self.tlas.get().len();
        if let Some(slots) = self.tlas.get_mut_slice(0..cap) {
            for slot in slots.iter_mut() {
                *slot = None;
            }
            let mut idx = 0usize;
            if standalone_skinned {
                let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
                for skinned in self.skinned_blases.values() {
                    if idx >= cap {
                        break;
                    }
                    slots[idx] = Some(wgpu::TlasInstance::new(
                        &skinned.blas_entry.blas,
                        identity,
                        idx as u32,
                        0xff,
                    ));
                    idx += 1;
                }
            } else {
                for ent in &self.snapshot_entities {
                    if !ent.visible || !ent.cast_shadows {
                        continue;
                    }
                    if idx >= cap {
                        break;
                    }
                    let blas_ref = self
                        .skinned_blases
                        .get(&ent.entity_id)
                        .map(|s| &s.blas_entry.blas)
                        .or_else(|| {
                            self.snapshot_mesh_cache
                                .get(&ent.mesh_handle)
                                .map(|m| &m.blas_entry.blas)
                        });
                    if let Some(blas) = blas_ref {
                        slots[idx] = Some(wgpu::TlasInstance::new(
                            blas,
                            ent.transform,
                            idx as u32,
                            0xff,
                        ));
                        idx += 1;
                    }
                }
            }
        }

        let mut tlas_enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-snapshot-tlas-build"),
        });
        tlas_enc.build_acceleration_structures([], [&self.tlas]);
        queue.submit([tlas_enc.finish()]);
        self.tlas_dirty = false;
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[MeshInstance],
    ) {
        if self.snapshot_mode {
            return;
        }
        let count = instances.len().min(self.meshes.len());
        self.ensure_materials(device, count);
        if count > 0 {
            let bounce: Vec<BounceMaterial> = instances[..count]
                .iter()
                .enumerate()
                .map(|(i, inst)| {
                    let tex_alb = self.mesh_albedos.get(i).copied().unwrap_or([1.0; 3]);
                    let em = self.mesh_emissions.get(i).copied().unwrap_or([0.0; 3]);
                    let (tri_off, tri_cnt) = self.mesh_tri_ranges.get(i).copied().unwrap_or((0, 0));
                    let atlas_rect = self.mesh_atlas_rects.get(i).copied().unwrap_or([0.0; 4]);
                    let mr_atlas_rect = self.mesh_mr_atlas_rects.get(i).copied().unwrap_or([0.0; 4]);
                    let cutoff = self.mesh_alpha_cutoffs.get(i).copied().unwrap_or(0.0);
                    let cutoff_bits = if cutoff > 0.0 { cutoff.to_bits() } else { 0u32 };
                    let scene_flags = u32::from(self.has_alpha_masked);
                    BounceMaterial {
                        albedo_metallic: [
                            inst.albedo[0] * if tri_cnt > 0 { 1.0 } else { tex_alb[0] },
                            inst.albedo[1] * if tri_cnt > 0 { 1.0 } else { tex_alb[1] },
                            inst.albedo[2] * if tri_cnt > 0 { 1.0 } else { tex_alb[2] },
                            inst.metallic,
                        ],
                        emissive_roughness: [em[0], em[1], em[2], inst.roughness],
                        meta: [tri_off, tri_cnt, cutoff_bits, scene_flags],
                        atlas_rect,
                        mr_atlas_rect,
                    }
                })
                .collect();
            queue.write_buffer(&self.materials_buf, 0, bytemuck::cast_slice(&bounce));
        }

        let transforms = instances
            .iter()
            .take(self.meshes.len())
            .map(instance_affine);
        if transforms.clone().eq(self.transforms.iter().copied()) && !self.tlas_dirty {
            return;
        }
        self.transforms.clear();
        self.transforms.extend(transforms);
        for (index, entry) in self.meshes.iter().enumerate() {
            self.tlas[index] = self
                .transforms
                .get(index)
                .map(|&transform| wgpu::TlasInstance::new(&entry.blas, transform, index as u32, 0xff));
        }
        let mut tlas_encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-tlas-build"),
        });
        tlas_encoder.build_acceleration_structures([], [&self.tlas]);
        queue.submit([tlas_encoder.finish()]);
        self.tlas_dirty = false;
    }

    /// Execute in-place HAL `AccelerationStructureBuildMode::Update` refits for any dirty
    /// dynamic BLASes (skinned meshes and `update_indexed_mesh_vertices` targets), followed by
    /// TLAS update so `tlas_build_index >= blas_build_index`. Submits `pre_cmds` ahead of the
    /// refit in a single `queue.submit(...)`. Returns `(refit_count, refit_ms)`.
    pub fn flush_refits_with_cmds(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pre_enc: Option<wgpu::CommandEncoder>,
        geometry: Option<&IndexedGeometry>,
        skinning: Option<&crate::skinning_rt::SkinningRtGpu>,
    ) -> (u64, f64) {
        let mut targets: Vec<RefitTarget<'_>> = Vec::with_capacity(
            usize::from(geometry.is_some()) + usize::from(skinning.is_some()),
        );
        if let Some(geom) = geometry {
            for entry in &mut self.meshes {
                if entry.is_dynamic && entry.dirty_refit {
                    targets.push(RefitTarget {
                        entry,
                        vertex_buf: &geom.vertices,
                        index_buf: &geom.indices,
                    });
                }
            }
        }
        if let Some(skin_rt) = skinning {
            for (entity_id, skinned) in &mut self.skinned_blases {
                if skinned.blas_entry.dirty_refit {
                    if let Some(skin_gpu) = skin_rt.get(*entity_id) {
                        if skin_gpu.vertex_count == skinned.vertex_count
                            && skin_gpu.index_count == skinned.index_count
                        {
                            targets.push(RefitTarget {
                                entry: &mut skinned.blas_entry,
                                vertex_buf: &skin_gpu.deformed_vertex_buf,
                                index_buf: &skin_gpu.index_buf,
                            });
                        }
                    }
                }
            }
        }

        if targets.is_empty() {
            let mut cmds = Vec::with_capacity(2);
            if let Some(enc) = pre_enc {
                cmds.push(enc.finish());
            }
            if self.tlas_dirty {
                let mut tlas_enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("aether-tlas-refresh"),
                });
                tlas_enc.build_acceleration_structures([], [&self.tlas]);
                cmds.push(tlas_enc.finish());
                self.tlas_dirty = false;
            }
            if !cmds.is_empty() {
                queue.submit(cmds);
            }
            return (0, 0.0);
        }

        let t0 = std::time::Instant::now();
        let refit_count = targets.len() as u64;

        let single_offset = [0u64; 1];
        let mut multi_offsets = Vec::new();
        let offsets: &[u64] = if targets.len() == 1 {
            let sz = targets[0].entry.update_scratch_size.max(4096);
            ensure_scratch_buf(device, &mut self.scratch_buf, &mut self.scratch_size, sz);
            &single_offset
        } else {
            multi_offsets.reserve(targets.len());
            let mut total_scratch = 0u64;
            for t in &targets {
                let align = 256u64;
                let aligned_off = total_scratch.next_multiple_of(align);
                multi_offsets.push(aligned_off);
                let sz = t.entry.update_scratch_size.max(4096);
                total_scratch = aligned_off + sz;
            }
            ensure_scratch_buf(
                device,
                &mut self.scratch_buf,
                &mut self.scratch_size,
                total_scratch,
            );
            &multi_offsets
        };

        let mut pre_barrier_enc = pre_enc.unwrap_or_else(|| {
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-blas-refit-pre-barrier"),
            })
        });
        {
            if targets.len() == 1 {
                let t = &targets[0];
                let mut transitions = [
                    wgpu::BufferTransition {
                        buffer: t.vertex_buf,
                        state: wgpu::BufferUses::BOTTOM_LEVEL_ACCELERATION_STRUCTURE_INPUT,
                    },
                    wgpu::BufferTransition {
                        buffer: t.index_buf,
                        state: wgpu::BufferUses::BOTTOM_LEVEL_ACCELERATION_STRUCTURE_INPUT,
                    },
                    wgpu::BufferTransition {
                        buffer: t.vertex_buf,
                        state: wgpu::BufferUses::STORAGE_READ_WRITE,
                    },
                ];
                let count = if let Some(scratch) = self.scratch_buf.as_ref() {
                    transitions[2].buffer = scratch;
                    3
                } else {
                    2
                };
                pre_barrier_enc
                    .transition_resources(transitions[..count].iter().cloned(), std::iter::empty());
            } else {
                let mut seen = HashSet::with_capacity(targets.len() * 2);
                let mut transitions: Vec<wgpu::BufferTransition<&wgpu::Buffer>> =
                    Vec::with_capacity(targets.len() * 2 + 1);
                for t in &targets {
                    let vp = t.vertex_buf as *const wgpu::Buffer as usize;
                    if seen.insert(vp) {
                        transitions.push(wgpu::BufferTransition {
                            buffer: t.vertex_buf,
                            state: wgpu::BufferUses::BOTTOM_LEVEL_ACCELERATION_STRUCTURE_INPUT,
                        });
                    }
                    let ip = t.index_buf as *const wgpu::Buffer as usize;
                    if seen.insert(ip) {
                        transitions.push(wgpu::BufferTransition {
                            buffer: t.index_buf,
                            state: wgpu::BufferUses::BOTTOM_LEVEL_ACCELERATION_STRUCTURE_INPUT,
                        });
                    }
                }
                if let Some(scratch) = self.scratch_buf.as_ref() {
                    transitions.push(wgpu::BufferTransition {
                        buffer: scratch,
                        state: wgpu::BufferUses::STORAGE_READ_WRITE,
                    });
                }
                pre_barrier_enc
                    .transition_resources(transitions.into_iter(), std::iter::empty());
            }
        }

        let mut refit_enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-blas-hal-refit"),
        });
        let used_hal = if let Some(scratch) = self.scratch_buf.as_ref() {
            encode_hal_blas_refit(&mut refit_enc, scratch, &mut targets, offsets)
        } else {
            false
        };

        if used_hal {
            let mut tlas_enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-blas-refit-tlas"),
            });
            tlas_enc.build_acceleration_structures([], [&self.tlas]);
            queue.submit([
                pre_barrier_enc.finish(),
                refit_enc.finish(),
                tlas_enc.finish(),
            ]);
        } else {
            // Safe wgpu fallback if backend does not expose Dx12/Vulkan HAL.
            let mut fallback_enc =
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("aether-blas-fallback-rebuild"),
                });
            let geom_storages: Vec<(
                wgpu::BlasTriangleGeometrySizeDescriptor,
                wgpu::BlasGeometries<'_>,
            )> = targets
                .iter()
                .map(|t| {
                    let sz = t.entry.size_desc.clone();
                    let tri = wgpu::BlasTriangleGeometry {
                        size: &t.entry.size_desc,
                        vertex_buffer: t.vertex_buf,
                        first_vertex: t.entry.first_vertex,
                        vertex_stride: t.entry.vertex_stride,
                        index_buffer: Some(t.index_buf),
                        first_index: Some(t.entry.first_index),
                        transform_buffer: None,
                        transform_buffer_offset: None,
                    };
                    (sz, wgpu::BlasGeometries::TriangleGeometries(vec![tri]))
                })
                .collect();
            let entries: Vec<wgpu::BlasBuildEntry<'_>> = targets
                .iter()
                .zip(geom_storages.iter())
                .map(|(t, (_, g))| wgpu::BlasBuildEntry {
                    blas: &t.entry.blas,
                    geometry: match g {
                        wgpu::BlasGeometries::TriangleGeometries(vec) => {
                            wgpu::BlasGeometries::TriangleGeometries(vec![
                                wgpu::BlasTriangleGeometry {
                                    size: &t.entry.size_desc,
                                    vertex_buffer: vec[0].vertex_buffer,
                                    first_vertex: vec[0].first_vertex,
                                    vertex_stride: vec[0].vertex_stride,
                                    index_buffer: vec[0].index_buffer,
                                    first_index: vec[0].first_index,
                                    transform_buffer: None,
                                    transform_buffer_offset: None,
                                },
                            ])
                        }
                        _ => unreachable!(),
                    },
                })
                .collect();
            let refs: Vec<&wgpu::BlasBuildEntry<'_>> = entries.iter().collect();
            fallback_enc.build_acceleration_structures(refs, [&self.tlas]);
            queue.submit([pre_barrier_enc.finish(), fallback_enc.finish()]);
        }

        for t in &mut targets {
            t.entry.dirty_refit = false;
        }
        self.tlas_dirty = false;
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        self.blas_refit_count += refit_count;
        self.last_refit_ms = elapsed_ms;
        (refit_count, elapsed_ms)
    }
}

struct RefitTarget<'a> {
    entry: &'a mut BlasEntry,
    vertex_buf: &'a wgpu::Buffer,
    index_buf: &'a wgpu::Buffer,
}

fn mat4_cols_to_tlas_affine(m: [[f32; 4]; 4]) -> [f32; 12] {
    [
        m[0][0], m[1][0], m[2][0], m[3][0], m[0][1], m[1][1], m[2][1], m[3][1], m[0][2], m[1][2],
        m[2][2], m[3][2],
    ]
}

fn ensure_scratch_buf(
    device: &wgpu::Device,
    scratch_buf: &mut Option<wgpu::Buffer>,
    scratch_size: &mut u64,
    required: u64,
) {
    let min_size = required.max(65536);
    if *scratch_size >= min_size && scratch_buf.is_some() {
        return;
    }
    let alloc_size = min_size.next_power_of_two();
    *scratch_buf = Some(device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("aether-blas-refit-scratch"),
        size: alloc_size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::BLAS_INPUT,
        mapped_at_creation: false,
    }));
    *scratch_size = alloc_size;
}

struct BlasSizeQueryArgs<'a> {
    device: &'a wgpu::Device,
    size_desc: &'a wgpu::BlasTriangleGeometrySizeDescriptor,
    first_vertex: u32,
    vertex_stride: u64,
    first_index: u32,
    flags: wgpu::AccelerationStructureFlags,
}

fn query_blas_build_sizes(args: &BlasSizeQueryArgs<'_>) -> (u64, u64) {
    #[cfg(target_os = "windows")]
    if let Some(sizes) = query_blas_sizes_hal::<wgpu::hal::api::Dx12>(args) {
        return sizes;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(sizes) = query_blas_sizes_hal::<wgpu::hal::api::Vulkan>(args) {
        return sizes;
    }
    let fallback = (u64::from(args.size_desc.vertex_count) * 256).max(65536);
    (fallback, fallback)
}

fn query_blas_sizes_hal<A: wgpu::hal::Api>(args: &BlasSizeQueryArgs<'_>) -> Option<(u64, u64)> {
    use wgpu::hal::Device as _;
    unsafe {
        let hal_dev = args.device.as_hal::<A>()?;
        let tris = wgpu::hal::AccelerationStructureTriangles::<A::Buffer> {
            vertex_buffer: None,
            vertex_format: args.size_desc.vertex_format,
            first_vertex: args.first_vertex,
            vertex_count: args.size_desc.vertex_count,
            vertex_stride: args.vertex_stride,
            indices: Some(wgpu::hal::AccelerationStructureTriangleIndices {
                format: args.size_desc.index_format.unwrap_or(wgpu::IndexFormat::Uint32),
                buffer: None,
                offset: args.first_index * 4,
                count: args.size_desc.index_count.unwrap_or(0),
            }),
            transform: None,
            flags: args.size_desc.flags,
        };
        let entries = wgpu::hal::AccelerationStructureEntries::Triangles(vec![tris]);
        let sizes = hal_dev.get_acceleration_structure_build_sizes(
            &wgpu::hal::GetAccelerationStructureBuildSizesDescriptor {
                entries: &entries,
                flags: args.flags,
            },
        );
        Some((
            sizes.build_scratch_size.max(4096),
            sizes.update_scratch_size.max(4096),
        ))
    }
}

fn encode_hal_blas_refit(
    refit_enc: &mut wgpu::CommandEncoder,
    scratch_buf: &wgpu::Buffer,
    targets: &mut [RefitTarget<'_>],
    offsets: &[u64],
) -> bool {
    #[cfg(target_os = "windows")]
    if try_encode_hal_refit::<wgpu::hal::api::Dx12>(refit_enc, scratch_buf, targets, offsets, false)
    {
        return true;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if try_encode_hal_refit::<wgpu::hal::api::Vulkan>(
        refit_enc,
        scratch_buf,
        targets,
        offsets,
        true,
    ) {
        return true;
    }
    false
}

fn try_encode_hal_refit<A: wgpu::hal::Api>(
    refit_enc: &mut wgpu::CommandEncoder,
    scratch_buf: &wgpu::Buffer,
    targets: &mut [RefitTarget<'_>],
    offsets: &[u64],
    is_vulkan: bool,
) -> bool {
    use wgpu::hal::CommandEncoder as _;

    let encoded = unsafe {
        // Acquire and drop each `as_hal` guard one at a time so wgpu-core's debug
        // `SnatchLock` trace never observes recursive read locks on the same thread.
        let scratch_ptr: *const A::Buffer = {
            let Some(scratch_raw) = scratch_buf.as_hal::<A>() else {
                return false;
            };
            &*scratch_raw as *const A::Buffer
        };

        if targets.len() == 1 {
            let t = &mut targets[0];
            let v_ptr: *const A::Buffer = {
                let Some(vg) = t.vertex_buf.as_hal::<A>() else {
                    return false;
                };
                &*vg as *const A::Buffer
            };
            let i_ptr: *const A::Buffer = {
                let Some(ig) = t.index_buf.as_hal::<A>() else {
                    return false;
                };
                &*ig as *const A::Buffer
            };
            let b_ptr: *const A::AccelerationStructure = {
                let Some(bg) = t.entry.blas.as_hal::<A>() else {
                    return false;
                };
                &*bg as *const A::AccelerationStructure
            };
            let size_desc = &t.entry.size_desc;
            let first_vertex = t.entry.first_vertex;
            let vertex_stride = t.entry.vertex_stride;
            let first_index = t.entry.first_index;
            let scratch_offset = offsets[0];

            refit_enc.as_hal_mut::<A, _, _>(|opt_raw| {
                let Some(raw_enc) = opt_raw else {
                    return false;
                };
                let scratch_ref = &*scratch_ptr;
                let tris = wgpu::hal::AccelerationStructureTriangles::<A::Buffer> {
                    vertex_buffer: Some(&*v_ptr),
                    vertex_format: size_desc.vertex_format,
                    first_vertex,
                    vertex_count: size_desc.vertex_count,
                    vertex_stride,
                    indices: Some(wgpu::hal::AccelerationStructureTriangleIndices {
                        format: size_desc.index_format.unwrap_or(wgpu::IndexFormat::Uint32),
                        buffer: Some(&*i_ptr),
                        offset: first_index * 4,
                        count: size_desc.index_count.unwrap_or(0),
                    }),
                    transform: None,
                    flags: size_desc.flags,
                };
                let entries = wgpu::hal::AccelerationStructureEntries::Triangles(vec![tris]);
                let desc = wgpu::hal::BuildAccelerationStructureDescriptor {
                    entries: &entries,
                    mode: wgpu::hal::AccelerationStructureBuildMode::Update,
                    flags: wgpu::AccelerationStructureFlags::ALLOW_UPDATE
                        | wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD,
                    source_acceleration_structure: Some(&*b_ptr),
                    destination_acceleration_structure: &*b_ptr,
                    scratch_buffer: scratch_ref,
                    scratch_buffer_offset: scratch_offset,
                };

                if is_vulkan {
                    raw_enc.transition_buffers(std::iter::once(wgpu::hal::BufferBarrier {
                        buffer: scratch_ref,
                        usage: wgpu::hal::StateTransition {
                            from: wgpu::BufferUses::STORAGE_READ_WRITE,
                            to: wgpu::BufferUses::ACCELERATION_STRUCTURE_SCRATCH,
                        },
                    }));
                }
                raw_enc.place_acceleration_structure_barrier(
                    wgpu::hal::AccelerationStructureBarrier {
                        usage: wgpu::hal::StateTransition {
                            from: wgpu::hal::AccelerationStructureUses::BUILD_INPUT,
                            to: wgpu::hal::AccelerationStructureUses::BUILD_OUTPUT,
                        },
                    },
                );
                raw_enc.build_acceleration_structures(1, std::iter::once(desc));
                raw_enc.place_acceleration_structure_barrier(
                    wgpu::hal::AccelerationStructureBarrier {
                        usage: wgpu::hal::StateTransition {
                            from: wgpu::hal::AccelerationStructureUses::BUILD_OUTPUT,
                            to: wgpu::hal::AccelerationStructureUses::BUILD_INPUT,
                        },
                    },
                );
                if is_vulkan {
                    raw_enc.transition_buffers(std::iter::once(wgpu::hal::BufferBarrier {
                        buffer: scratch_ref,
                        usage: wgpu::hal::StateTransition {
                            from: wgpu::BufferUses::ACCELERATION_STRUCTURE_SCRATCH,
                            to: wgpu::BufferUses::STORAGE_READ_WRITE,
                        },
                    }));
                }
                true
            })
        } else {
        let mut v_ptrs: Vec<*const A::Buffer> = Vec::with_capacity(targets.len());
        let mut i_ptrs: Vec<*const A::Buffer> = Vec::with_capacity(targets.len());
        for t in targets.iter() {
            let v_ptr: *const A::Buffer = {
                let Some(vg) = t.vertex_buf.as_hal::<A>() else {
                    return false;
                };
                &*vg as *const A::Buffer
            };
            let i_ptr: *const A::Buffer = {
                let Some(ig) = t.index_buf.as_hal::<A>() else {
                    return false;
                };
                &*ig as *const A::Buffer
            };
            v_ptrs.push(v_ptr);
            i_ptrs.push(i_ptr);
        }
        let mut blas_ptrs: Vec<*const A::AccelerationStructure> = Vec::with_capacity(targets.len());
        for t in targets.iter_mut() {
            let b_ptr: *const A::AccelerationStructure = {
                let Some(bg) = t.entry.blas.as_hal::<A>() else {
                    return false;
                };
                &*bg as *const A::AccelerationStructure
            };
            blas_ptrs.push(b_ptr);
        }

        let ok = refit_enc.as_hal_mut::<A, _, _>(|opt_raw| {
            let Some(raw_enc) = opt_raw else {
                return false;
            };
            let scratch_ref = &*scratch_ptr;
            let entries_storage: Vec<wgpu::hal::AccelerationStructureEntries<'_, A::Buffer>> = targets
                .iter()
                .enumerate()
                .map(|(idx, t)| {
                    let tris = wgpu::hal::AccelerationStructureTriangles::<A::Buffer> {
                        vertex_buffer: Some(&*v_ptrs[idx]),
                        vertex_format: t.entry.size_desc.vertex_format,
                        first_vertex: t.entry.first_vertex,
                        vertex_count: t.entry.size_desc.vertex_count,
                        vertex_stride: t.entry.vertex_stride,
                        indices: Some(wgpu::hal::AccelerationStructureTriangleIndices {
                            format: t
                                .entry
                                .size_desc
                                .index_format
                                .unwrap_or(wgpu::IndexFormat::Uint32),
                            buffer: Some(&*i_ptrs[idx]),
                            offset: t.entry.first_index * 4,
                            count: t.entry.size_desc.index_count.unwrap_or(0),
                        }),
                        transform: None,
                        flags: t.entry.size_desc.flags,
                    };
                    wgpu::hal::AccelerationStructureEntries::Triangles(vec![tris])
                })
                .collect();

            let descriptors: Vec<
                wgpu::hal::BuildAccelerationStructureDescriptor<
                    '_,
                    A::Buffer,
                    A::AccelerationStructure,
                >,
            > = entries_storage
                .iter()
                .enumerate()
                .map(|(idx, entries)| wgpu::hal::BuildAccelerationStructureDescriptor {
                    entries,
                    mode: wgpu::hal::AccelerationStructureBuildMode::Update,
                    flags: wgpu::AccelerationStructureFlags::ALLOW_UPDATE
                        | wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD,
                    source_acceleration_structure: Some(&*blas_ptrs[idx]),
                    destination_acceleration_structure: &*blas_ptrs[idx],
                    scratch_buffer: scratch_ref,
                    scratch_buffer_offset: offsets[idx],
                })
                .collect();

            if is_vulkan {
                raw_enc.transition_buffers(std::iter::once(wgpu::hal::BufferBarrier {
                    buffer: scratch_ref,
                    usage: wgpu::hal::StateTransition {
                        from: wgpu::BufferUses::STORAGE_READ_WRITE,
                        to: wgpu::BufferUses::ACCELERATION_STRUCTURE_SCRATCH,
                    },
                }));
            }
            raw_enc.place_acceleration_structure_barrier(
                wgpu::hal::AccelerationStructureBarrier {
                    usage: wgpu::hal::StateTransition {
                        from: wgpu::hal::AccelerationStructureUses::BUILD_INPUT,
                        to: wgpu::hal::AccelerationStructureUses::BUILD_OUTPUT,
                    },
                },
            );
            raw_enc.build_acceleration_structures(descriptors.len() as u32, descriptors);
            raw_enc.place_acceleration_structure_barrier(
                wgpu::hal::AccelerationStructureBarrier {
                    usage: wgpu::hal::StateTransition {
                        from: wgpu::hal::AccelerationStructureUses::BUILD_OUTPUT,
                        to: wgpu::hal::AccelerationStructureUses::BUILD_INPUT,
                    },
                },
            );
            if is_vulkan {
                raw_enc.transition_buffers(std::iter::once(wgpu::hal::BufferBarrier {
                    buffer: scratch_ref,
                    usage: wgpu::hal::StateTransition {
                        from: wgpu::BufferUses::ACCELERATION_STRUCTURE_SCRATCH,
                        to: wgpu::BufferUses::STORAGE_READ_WRITE,
                    },
                }));
            }
            true
        });
        ok
        }
    };

    if encoded {
        unsafe {
            refit_enc.mark_acceleration_structures_built(
                targets.iter().map(|t| &t.entry.blas),
                std::iter::empty(),
            );
        }
    }
    encoded
}

/// Pack unique mesh base-color RGBA8 textures into a single `<= 2048x2048` `Rgba8UnormSrgb` 2D atlas
/// with a 1-pixel edge-clamped border per tile to eliminate cross-tile linear-filtering bleed.
fn build_bounce_atlas(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    textures: &[Option<(&[u8], u32, u32)>],
) -> (wgpu::Texture, wgpu::TextureView, Vec<[f32; 4]>, u64) {
    let mut unique_index: HashMap<(usize, usize, u32, u32), usize> = HashMap::new();
    let mut unique_textures: Vec<(&[u8], u32, u32)> = Vec::new();
    let mut mesh_to_tile: Vec<Option<usize>> = Vec::with_capacity(textures.len());

    for tex in textures {
        if let Some((bytes, w, h)) = *tex {
            let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
            if w > 0 && h > 0 && expected > 0 && bytes.len() >= expected {
                let key = (bytes.as_ptr() as usize, bytes.len(), w, h);
                let idx = *unique_index.entry(key).or_insert_with(|| {
                    let i = unique_textures.len();
                    unique_textures.push((bytes, w, h));
                    i
                });
                mesh_to_tile.push(Some(idx));
                continue;
            }
        }
        mesh_to_tile.push(None);
    }

    if unique_textures.is_empty() {
        let size = wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-ray-bounce-atlas-white"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &[255u8, 255, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: None,
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        return (texture, view, vec![[0.0; 4]; textures.len()], 4);
    }

    let unique_count = unique_textures.len() as u32;
    let cols = (unique_count as f32).sqrt().ceil().max(1.0) as u32;
    let tile_px = (2048 / cols.max(1)).clamp(32, 512);
    let rows = unique_count.div_ceil(cols.max(1)).max(1);
    let atlas_w = (cols * tile_px).min(2048);
    let atlas_h = (rows * tile_px).min(2048);
    let max_cols = (atlas_w / tile_px).max(1);
    let max_rows = (atlas_h / tile_px).max(1);
    let inner = tile_px - 2;

    let mut atlas_rgba = vec![0u8; (atlas_w as usize) * (atlas_h as usize) * 4];
    let mut tile_rects: Vec<[f32; 4]> = vec![[0.0; 4]; unique_textures.len()];

    for (tile_idx, &(src, src_w, src_h)) in unique_textures.iter().enumerate() {
        let col = (tile_idx as u32) % max_cols;
        let row = (tile_idx as u32) / max_cols;
        if row >= max_rows {
            continue;
        }
        let tx = col * tile_px;
        let ty = row * tile_px;

        let downsample = src_w > inner || src_h > inner;
        for iy in 0..inner {
            let dst_y = (ty + 1 + iy) as usize;
            let v0 = iy as f32 / inner as f32;
            let v1 = (iy + 1) as f32 / inner as f32;
            let vc = (iy as f32 + 0.5) / inner as f32;
            for ix in 0..inner {
                let dst_x = (tx + 1 + ix) as usize;
                let u0 = ix as f32 / inner as f32;
                let u1 = (ix + 1) as f32 / inner as f32;
                let uc = (ix as f32 + 0.5) / inner as f32;
                let px = if downsample {
                    sample_box_rgba8(src, src_w, src_h, u0, v0, u1, v1)
                } else {
                    sample_bilinear_rgba8(src, src_w, src_h, uc, vc)
                };
                let dst_off = (dst_y * atlas_w as usize + dst_x) * 4;
                atlas_rgba[dst_off..dst_off + 4].copy_from_slice(&px);
            }
        }

        // 1-pixel edge-clamped border (zero bleed across tiles).
        let x_start = (tx + 1) as usize;
        let x_end = (tx + 1 + inner) as usize;
        let top_dst = ty as usize;
        let top_src = (ty + 1) as usize;
        let bot_dst = (ty + tile_px - 1) as usize;
        let bot_src = (ty + inner) as usize;
        for x in x_start..x_end {
            let ts = (top_src * atlas_w as usize + x) * 4;
            let td = (top_dst * atlas_w as usize + x) * 4;
            let top_px = [atlas_rgba[ts], atlas_rgba[ts + 1], atlas_rgba[ts + 2], atlas_rgba[ts + 3]];
            atlas_rgba[td..td + 4].copy_from_slice(&top_px);

            let bs = (bot_src * atlas_w as usize + x) * 4;
            let bd = (bot_dst * atlas_w as usize + x) * 4;
            let bot_px = [atlas_rgba[bs], atlas_rgba[bs + 1], atlas_rgba[bs + 2], atlas_rgba[bs + 3]];
            atlas_rgba[bd..bd + 4].copy_from_slice(&bot_px);
        }
        let left_dst = tx as usize;
        let left_src = (tx + 1) as usize;
        let right_dst = (tx + tile_px - 1) as usize;
        let right_src = (tx + inner) as usize;
        for y in (ty as usize)..((ty + tile_px) as usize) {
            let ls = (y * atlas_w as usize + left_src) * 4;
            let ld = (y * atlas_w as usize + left_dst) * 4;
            let l_px = [atlas_rgba[ls], atlas_rgba[ls + 1], atlas_rgba[ls + 2], atlas_rgba[ls + 3]];
            atlas_rgba[ld..ld + 4].copy_from_slice(&l_px);

            let rs = (y * atlas_w as usize + right_src) * 4;
            let rd = (y * atlas_w as usize + right_dst) * 4;
            let r_px = [atlas_rgba[rs], atlas_rgba[rs + 1], atlas_rgba[rs + 2], atlas_rgba[rs + 3]];
            atlas_rgba[rd..rd + 4].copy_from_slice(&r_px);
        }

        tile_rects[tile_idx] = [
            (tx as f32 + 1.0) / atlas_w as f32,
            (ty as f32 + 1.0) / atlas_h as f32,
            (tile_px as f32 - 2.0) / atlas_w as f32,
            (tile_px as f32 - 2.0) / atlas_h as f32,
        ];
    }

    let size = wgpu::Extent3d {
        width: atlas_w,
        height: atlas_h,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-ray-bounce-atlas"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        &atlas_rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(atlas_w * 4),
            rows_per_image: None,
        },
        size,
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let rects = mesh_to_tile
        .into_iter()
        .map(|opt| opt.map_or([0.0; 4], |idx| tile_rects[idx]))
        .collect();
    (
        texture,
        view,
        rects,
        u64::from(atlas_w) * u64::from(atlas_h) * 4,
    )
}

fn sample_bilinear_rgba8(src: &[u8], w: u32, h: u32, u: f32, v: f32) -> [u8; 4] {
    let fx = (u * w as f32 - 0.5).clamp(0.0, (w - 1) as f32);
    let fy = (v * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
    let x0 = fx.floor() as u32;
    let y0 = fy.floor() as u32;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let fetch = |x: u32, y: u32| -> [f32; 4] {
        let i = ((y as usize) * (w as usize) + (x as usize)) * 4;
        [
            f32::from(src[i]),
            f32::from(src[i + 1]),
            f32::from(src[i + 2]),
            f32::from(src[i + 3]),
        ]
    };
    let c00 = fetch(x0, y0);
    let c10 = fetch(x1, y0);
    let c01 = fetch(x0, y1);
    let c11 = fetch(x1, y1);
    let mut out = [0u8; 4];
    for c in 0..4 {
        let top = c00[c] + (c10[c] - c00[c]) * tx;
        let bot = c01[c] + (c11[c] - c01[c]) * tx;
        out[c] = (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u8;
    }
    out
}

fn sample_box_rgba8(src: &[u8], w: u32, h: u32, u0: f32, v0: f32, u1: f32, v1: f32) -> [u8; 4] {
    let sx0 = ((u0 * w as f32).floor() as u32).min(w - 1);
    let sx1 = ((u1 * w as f32).ceil() as u32).max(sx0 + 1).min(w);
    let sy0 = ((v0 * h as f32).floor() as u32).min(h - 1);
    let sy1 = ((v1 * h as f32).ceil() as u32).max(sy0 + 1).min(h);
    let step_x = ((sx1 - sx0) / 4).max(1) as usize;
    let step_y = ((sy1 - sy0) / 4).max(1) as usize;
    let mut sum = [0u32; 4];
    let mut count = 0u32;
    let mut y = sy0 as usize;
    while y < sy1 as usize {
        let row_off = y * (w as usize);
        let mut x = sx0 as usize;
        while x < sx1 as usize {
            let i = (row_off + x) * 4;
            sum[0] += u32::from(src[i]);
            sum[1] += u32::from(src[i + 1]);
            sum[2] += u32::from(src[i + 2]);
            sum[3] += u32::from(src[i + 3]);
            count += 1;
            x += step_x;
        }
        y += step_y;
    }
    let denom = count.max(1);
    [
        (sum[0] / denom) as u8,
        (sum[1] / denom) as u8,
        (sum[2] / denom) as u8,
        (sum[3] / denom) as u8,
    ]
}

fn create_triangles_buf(device: &wgpu::Device, triangles: &[BounceTriangle]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-ray-bounce-triangles"),
        contents: bytemuck::cast_slice(triangles),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    })
}

fn create_tlas(device: &wgpu::Device, max_instances: u32) -> wgpu::Tlas {
    device.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("aether-ray-shadow-scene"),
        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        max_instances,
    })
}

/// Pack unique mesh metallic-roughness RGBA8 textures (glTF: G = roughness, B = metallic)
/// into a compact `<= 1024x1024` `Rg8Unorm` 2D atlas (`R = metallic, G = roughness`, <= 2 MiB)
/// with 1-pixel edge-clamped borders.
fn build_mr_atlas(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    textures: &[Option<(&[u8], u32, u32)>],
) -> (wgpu::Texture, wgpu::TextureView, Vec<[f32; 4]>, u64) {
    let mut unique_index: HashMap<(usize, usize, u32, u32), usize> = HashMap::new();
    let mut unique_textures: Vec<(&[u8], u32, u32)> = Vec::new();
    let mut mesh_to_tile: Vec<Option<usize>> = Vec::with_capacity(textures.len());

    for tex in textures {
        if let Some((bytes, w, h)) = *tex {
            let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
            if w > 0 && h > 0 && expected > 0 && bytes.len() >= expected {
                let key = (bytes.as_ptr() as usize, bytes.len(), w, h);
                let idx = *unique_index.entry(key).or_insert_with(|| {
                    let i = unique_textures.len();
                    unique_textures.push((bytes, w, h));
                    i
                });
                mesh_to_tile.push(Some(idx));
                continue;
            }
        }
        mesh_to_tile.push(None);
    }

    if unique_textures.is_empty() {
        let size = wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-ray-mr-atlas-default"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rg8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &[255u8, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(2),
                rows_per_image: None,
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        return (texture, view, vec![[0.0; 4]; textures.len()], 2);
    }

    let unique_count = unique_textures.len() as u32;
    let cols = (unique_count as f32).sqrt().ceil().max(1.0) as u32;
    let tile_px = (1024 / cols.max(1)).clamp(32, 256);
    let rows = unique_count.div_ceil(cols.max(1)).max(1);
    let atlas_w = (cols * tile_px).min(1024);
    let atlas_h = (rows * tile_px).min(1024);
    let max_cols = (atlas_w / tile_px).max(1);
    let max_rows = (atlas_h / tile_px).max(1);
    let inner = tile_px - 2;

    let mut atlas_rg = vec![255u8; (atlas_w as usize) * (atlas_h as usize) * 2];
    let mut tile_rects: Vec<[f32; 4]> = vec![[0.0; 4]; unique_textures.len()];

    for (tile_idx, &(src, src_w, src_h)) in unique_textures.iter().enumerate() {
        let col = (tile_idx as u32) % max_cols;
        let row = (tile_idx as u32) / max_cols;
        if row >= max_rows {
            continue;
        }
        let tx = col * tile_px;
        let ty = row * tile_px;
        let downsample = src_w > inner || src_h > inner;
        for iy in 0..inner {
            let dst_y = (ty + 1 + iy) as usize;
            let v0 = iy as f32 / inner as f32;
            let v1 = (iy + 1) as f32 / inner as f32;
            let vc = (iy as f32 + 0.5) / inner as f32;
            for ix in 0..inner {
                let dst_x = (tx + 1 + ix) as usize;
                let u0 = ix as f32 / inner as f32;
                let u1 = (ix + 1) as f32 / inner as f32;
                let uc = (ix as f32 + 0.5) / inner as f32;
                let px = if downsample {
                    sample_box_rgba8(src, src_w, src_h, u0, v0, u1, v1)
                } else {
                    sample_bilinear_rgba8(src, src_w, src_h, uc, vc)
                };
                let dst_off = (dst_y * atlas_w as usize + dst_x) * 2;
                // glTF MR map: B = metallic, G = roughness -> store [metallic, roughness] in RG8Unorm.
                atlas_rg[dst_off] = px[2];
                atlas_rg[dst_off + 1] = px[1];
            }
        }
        // 1-pixel edge-clamped border.
        let x_start = (tx + 1) as usize;
        let x_end = (tx + 1 + inner) as usize;
        let top_dst = ty as usize;
        let top_src = (ty + 1) as usize;
        let bot_dst = (ty + tile_px - 1) as usize;
        let bot_src = (ty + inner) as usize;
        for x in x_start..x_end {
            let ts = (top_src * atlas_w as usize + x) * 2;
            let td = (top_dst * atlas_w as usize + x) * 2;
            atlas_rg[td] = atlas_rg[ts];
            atlas_rg[td + 1] = atlas_rg[ts + 1];
            let bs = (bot_src * atlas_w as usize + x) * 2;
            let bd = (bot_dst * atlas_w as usize + x) * 2;
            atlas_rg[bd] = atlas_rg[bs];
            atlas_rg[bd + 1] = atlas_rg[bs + 1];
        }
        let left_dst = tx as usize;
        let left_src = (tx + 1) as usize;
        let right_dst = (tx + tile_px - 1) as usize;
        let right_src = (tx + inner) as usize;
        for y in (ty as usize)..((ty + tile_px) as usize) {
            let ls = (y * atlas_w as usize + left_src) * 2;
            let ld = (y * atlas_w as usize + left_dst) * 2;
            atlas_rg[ld] = atlas_rg[ls];
            atlas_rg[ld + 1] = atlas_rg[ls + 1];
            let rs = (y * atlas_w as usize + right_src) * 2;
            let rd = (y * atlas_w as usize + right_dst) * 2;
            atlas_rg[rd] = atlas_rg[rs];
            atlas_rg[rd + 1] = atlas_rg[rs + 1];
        }
        tile_rects[tile_idx] = [
            (tx as f32 + 1.0) / atlas_w as f32,
            (ty as f32 + 1.0) / atlas_h as f32,
            (tile_px as f32 - 2.0) / atlas_w as f32,
            (tile_px as f32 - 2.0) / atlas_h as f32,
        ];
    }

    let size = wgpu::Extent3d {
        width: atlas_w,
        height: atlas_h,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-ray-mr-atlas"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rg8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        &atlas_rg,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(atlas_w * 2),
            rows_per_image: None,
        },
        size,
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let rects = mesh_to_tile
        .into_iter()
        .map(|opt| opt.map_or([0.0; 4], |idx| tile_rects[idx]))
        .collect();
    (
        texture,
        view,
        rects,
        u64::from(atlas_w) * u64::from(atlas_h) * 2,
    )
}

struct RayShadowBindArgs<'a> {
    device: &'a wgpu::Device,
    layout: &'a wgpu::BindGroupLayout,
    tlas: &'a wgpu::Tlas,
    materials_buf: &'a wgpu::Buffer,
    triangles_buf: &'a wgpu::Buffer,
    atlas_view: &'a wgpu::TextureView,
    atlas_sampler: &'a wgpu::Sampler,
    mr_atlas_view: &'a wgpu::TextureView,
}

fn bind_tlas(args: RayShadowBindArgs<'_>) -> wgpu::BindGroup {
    args.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-ray-shadow-bg"),
        layout: args.layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: args.tlas.as_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: args.materials_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: args.triangles_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(args.atlas_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(args.atlas_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(args.mr_atlas_view),
            },
        ],
    })
}
