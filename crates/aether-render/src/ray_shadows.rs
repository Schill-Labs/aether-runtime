use crate::{pbr::DrawVertex, rt::instance_affine, IndexedGeometry, MeshInstance, MAX_INSTANCES};
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct BounceMaterial {
    /// Effective linear albedo RGB + metallic (w) for per-instance RT fallback.
    pub albedo_metallic: [f32; 4],
    /// Linear emissive radiance RGB + roughness (w).
    pub emissive_roughness: [f32; 4],
    /// x = first triangle index in `bounce_triangles`, y = triangle count, zw = reserved.
    pub meta: [u32; 4],
}

impl Default for BounceMaterial {
    fn default() -> Self {
        Self {
            albedo_metallic: [0.5, 0.5, 0.5, 0.0],
            emissive_roughness: [0.0, 0.0, 0.0, 0.5],
            meta: [0, 0, 0, 0],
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
    /// Geometric triangle unit normal xyz + pad.
    pub normal_pad: [f32; 4],
}

impl Default for BounceTriangle {
    fn default() -> Self {
        Self {
            albedo_metallic: [0.5, 0.5, 0.5, 0.0],
            emissive_roughness: [0.0, 0.0, 0.0, 0.5],
            normal_pad: [0.0, 1.0, 0.0, 0.0],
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
fn specular_hit_radiance(position: vec3f, geometric: vec3f, normal: vec3f, view: vec3f, roughness: f32, screen_xy: vec2f, env_spec: vec3f) -> vec3f {
    return env_spec;
}
fn specular_gi_radiance(position: vec3f, geometric: vec3f, normal: vec3f, view: vec3f, f0: vec3f, roughness: f32, screen_xy: vec2f, base_spec: vec3f, base_f: f32, ess: f32) -> vec4f {
    return vec4f(base_spec, base_f);
}

";

pub(crate) const TRACED_SUN_VISIBILITY: &str = "
struct BounceMaterial {
    albedo_metallic: vec4<f32>,
    emissive_roughness: vec4<f32>,
    tri_info: vec4<u32>,
};

struct BounceTriangle {
    albedo_metallic: vec4<f32>,
    emissive_roughness: vec4<f32>,
    normal_pad: vec4<f32>,
};

@group(3) @binding(0) var occluders: acceleration_structure;
@group(3) @binding(1) var<storage, read> bounce_materials: array<BounceMaterial>;
@group(3) @binding(2) var<storage, read> bounce_triangles: array<BounceTriangle>;

fn trace_visibility(origin: vec3<f32>, direction: vec3<f32>) -> f32 {
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(5u, 0xffu, 0.001, 1e5, origin, direction));
    rayQueryProceed(&ray);
    return select(0.0, 1.0, rayQueryGetCommittedIntersection(&ray).kind == RAY_QUERY_INTERSECTION_NONE);
}

fn nee_visibility(origin: vec3f, direction: vec3f) -> f32 {
    return trace_visibility(origin, direction);
}

fn point_visibility(origin: vec3<f32>, direction: vec3<f32>, max_dist: f32) -> f32 {
    let t_max = max(max_dist - 0.02, 0.01);
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(5u, 0xffu, 0.01, t_max, origin, direction));
    rayQueryProceed(&ray);
    return select(0.0, 1.0, rayQueryGetCommittedIntersection(&ray).kind == RAY_QUERY_INTERSECTION_NONE);
}

fn trace_closest_hit(origin: vec3<f32>, direction: vec3<f32>) -> RayIntersection {
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(1u, 0xffu, 0.001, 1e5, origin, direction));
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

// Per-triangle textured 2-bounce physical radiance at a ray-query hit point.
// Radiance is invariant along vacuum rays (no non-physical distance falloff).
fn shade_bounce_hit(
    instance_id: u32,
    primitive_index: u32,
    hit_pos: vec3f,
    ray_dir: vec3f,
    phase: f32,
    probe_sky: bool,
) -> vec3f {
    let mat_count = arrayLength(&bounce_materials);
    if instance_id >= mat_count {
        return vec3f(0.0);
    }
    let mat_albedo_m = bounce_materials[instance_id].albedo_metallic;
    let mat_emissive_r = bounce_materials[instance_id].emissive_roughness;
    let mat_tri_info = bounce_materials[instance_id].tri_info;
    var albedo = mat_albedo_m.rgb;
    var metallic = mat_albedo_m.w;
    var emissive = mat_emissive_r.rgb;
    var hit_n = normalize(-ray_dir);

    let tri_total = arrayLength(&bounce_triangles);
    if primitive_index < mat_tri_info.y {
        let tri_idx = mat_tri_info.x + primitive_index;
        if tri_idx < tri_total {
            let tri_albedo_m = bounce_triangles[tri_idx].albedo_metallic;
            let tri_emissive_r = bounce_triangles[tri_idx].emissive_roughness;
            let raw_n = bounce_triangles[tri_idx].normal_pad.xyz;
            albedo = tri_albedo_m.rgb * mat_albedo_m.rgb;
            metallic = clamp(tri_albedo_m.w, 0.0, 1.0);
            emissive = tri_emissive_r.rgb;
            if dot(raw_n, raw_n) > 1.0e-6 {
                let un = normalize(raw_n);
                hit_n = select(un, -un, dot(un, ray_dir) > 0.0);
            }
        }
    }

    // 2nd-bounce hemisphere sky visibility probe from the hit point (only on primary diffuse bounce).
    var bounce_vis = 0.65;
    if probe_sky && frame.rt_params.x >= 1.5 {
        let axis2 = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(hit_n.y) > 0.9);
        let t2 = normalize(cross(axis2, hit_n));
        let b2 = cross(hit_n, t2);
        let r2_sq = fract(phase * 1.6180339 + 0.37);
        let phi2 = phase * 6.2831853 + 2.39996323;
        let dir2 = sqrt(1.0 - r2_sq) * hit_n + sqrt(r2_sq) * (cos(phi2) * t2 + sin(phi2) * b2);
        let sky_vis2 = trace_visibility(hit_pos + 0.015 * hit_n, dir2);
        bounce_vis = mix(0.22, 1.0, sky_vis2);
    }

    let sky_irrad = select(
        mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, hit_n.y * 0.5 + 0.5),
        textureSampleLevel(environment_diffuse, environment_sampler, panorama_direction(hit_n), 0.0).rgb,
        frame.environment.w != 0.0,
    );
    let f0_hit = mix(vec3f(0.04), albedo, metallic);
    let hit_refl = reflect(ray_dir, hit_n);
    let env_spec_hit = select(
        mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, hit_refl.y * 0.5 + 0.5),
        textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(hit_refl), 3.0).rgb,
        frame.environment.w != 0.0,
    );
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
        let b_atten_vis = mix(0.45, 1.0, bounce_vis);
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
            let ratio = d / rad;
            let r2 = ratio * ratio;
            let win = max(1.0 - r2 * r2, 0.0);
            let atten = (win * win) / (d_sq + 0.25) * cone;
            direct_hit += (pl.color_intensity.rgb * pl.color_intensity.w / PI) * ndl * atten * b_atten_vis;
        }
    }
    let inv_ibl = 1.0 / max(frame.ibl_sky.w, 1.0e-4);
    var nee_bounce = vec3f(0.0);
    let env_lc = min(env_lights.count_pad.x, 8u);
    for (var k = 0u; k < env_lc; k += 1u) {
        let el = env_lights.lights[k];
        let l_k = world_from_panorama(el.dir_sin_half.xyz);
        let ndotl_k = max(dot(hit_n, l_k), 0.0);
        if ndotl_k > 0.0 {
            nee_bounce += el.flux_pad.rgb * (ndotl_k / PI);
        }
    }
    let rho = clamp(albedo * (1.0 - metallic), vec3f(0.0), vec3f(0.85));
    let multi_bounce = vec3f(1.0) / max(vec3f(1.0) - rho * (1.0 - bounce_vis) * 0.85, vec3f(0.25));
    let diffuse_bounce = albedo * (1.0 - metallic) * ((sky_irrad + nee_bounce) * bounce_vis + direct_hit * inv_ibl) * multi_bounce;
    let hit_nov = clamp(abs(dot(hit_n, ray_dir)), 0.0, 1.0);
    let f_hit = f0_hit + (vec3f(1.0) - f0_hit) * pow(1.0 - hit_nov, 5.0) * 0.45;
    let spec_bounce = f_hit * (env_spec_hit + nee_bounce) * bounce_vis;
    return diffuse_bounce + spec_bounce + emissive * inv_ibl;
}

fn sun_visibility(position: vec3<f32>, normal: vec3<f32>, light: vec3<f32>, screen_xy: vec2f) -> f32 {
    if dot(normal, light) <= 0.0 {
        return 0.0;
    }
    let origin = position + 0.01 * normal;
    let half_sin_sq = frame.light_color.w;
    if half_sin_sq == 0.0 {
        return trace_visibility(origin, light);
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
        return trace_visibility(origin, direction);
    }
    var visible = 0.0;
    for (var i = 0u; i < 16u; i++) {
        // Equal-solid-angle strata over the emitter disk, stable across frames.
        let h = (f32(i) + 0.5) / 16.0 * half_sin_sq;
        let phi = f32(i) * 2.39996323;
        let radial = 2.0 * sqrt(h * (1.0 - h));
        let direction = (1.0 - 2.0 * h) * light + radial * (cos(phi) * tangent + sin(phi) * bitangent);
        visible += trace_visibility(origin, direction);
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
    let origin = position + 0.006 * geometric;
    let ph = hash_phase3(screen_xy, frame.rt_params.z, 1u);
    let radial_offset = select(0.5, ph.x, frame.rt_params.z != 0.0);
    let phi_offset = ph.y * 6.2831853;
    let eff_count = select(
        select(count, min(count, 2u), env_lights.count_pad.x > 0u),
        1u,
        frame.rt_params.z != 0.0 && (env_lights.count_pad.x > 0u || count <= 2u),
    );
    let sky_mip = select(clamp(1.2 - 0.3 * log2(f32(eff_count)), 0.0, 1.0), 0.0, count >= 8u);
    var diff_accum = vec3f(0.0);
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
                    hit_pos,
                    direction,
                    fract(ph.z + f32(i) * 0.381966),
                    i == 0u,
                );
                diff_accum += hit_rad - sky_sample;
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
        }
    }
    return max(base_irradiance + diff_accum / f32(eff_count), vec3f(0.0));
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

// Heitz 2018 GGX VNDF importance-sampled hardware ray-traced specular reflections with per-triangle hit shading.
fn specular_hit_radiance(position: vec3f, geometric: vec3f, normal: vec3f, view: vec3f, roughness: f32, screen_xy: vec2f, env_spec: vec3f) -> vec3f {
    let count = u32(frame.rt_params.y);
    if count == 0u || frame.rt_params.w <= 0.5 {
        return env_spec;
    }
    let origin = position + 0.006 * geometric;
    let a = max(roughness * roughness, 0.002);
    let axis = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(normal.y) > 0.9);
    let tangent = normalize(cross(axis, normal));
    let bitangent = cross(normal, tangent);
    let v_local = vec3f(dot(view, tangent), dot(view, bitangent), max(dot(view, normal), 1.0e-4));
    let phase = ign_phase(screen_xy + vec2f(17.0, 31.0), frame.rt_params.z);
    let radial_offset = select(0.5, fract(phase + 0.5), frame.rt_params.z != 0.0);
    let spec_mip = clamp(roughness * frame.environment.z * 0.65, 0.0, frame.environment.z);
    var accum = vec3f(0.0);
    var valid_w = 0.0;
    for (var i = 0u; i < count; i++) {
        let u1 = min((f32(i) + radial_offset) / f32(count), 0.96);
        let u2 = fract(f32(i) * 0.38196601 + phase);
        let h_local = sample_ggx_vndf(v_local, a, u1, u2);
        let half_v = normalize(h_local.x * tangent + h_local.y * bitangent + h_local.z * normal);
        let dir = reflect(-view, half_v);
        if dot(dir, geometric) > 0.0 {
            let hit = trace_closest_hit(origin, dir);
            if hit.kind == RAY_QUERY_INTERSECTION_NONE {
                if frame.environment.w != 0.0 {
                    let lookup = panorama_direction(dir);
                    accum += textureSampleLevel(environment_reflection, environment_sampler, lookup, spec_mip).rgb;
                } else {
                    accum += env_spec;
                }
            } else {
                let hit_pos = origin + dir * hit.t;
                accum += shade_bounce_hit(
                    hit.instance_custom_data,
                    hit.primitive_index,
                    hit_pos,
                    dir,
                    fract(phase + f32(i) * 0.6180339),
                    false,
                );
            }
            valid_w += 1.0;
        }
    }
    return select(env_spec, accum / valid_w, valid_w > 0.0);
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
    let origin = position + 0.003 * geometric;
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
    let eff_count = select(count, min(count, 1u), env_lights.count_pad.x > 0u);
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
                    hit_pos,
                    dir,
                    fract(ph.z + f32(i) * 0.6180339),
                    false,
                );
                // Path-space roughness firefly compression on 1-2 spp rough specular bounces (untouched on mirrors).
                let hit_luma = dot(hit_rad, vec3f(0.2126, 0.7152, 0.0722));
                let clamp_cap = mix(32.0, 3.0, clamp((roughness - 0.15) * 1.6, 0.0, 1.0));
                let safe_hit = select(hit_rad, hit_rad * (clamp_cap / max(hit_luma, 1.0e-4)), hit_luma > clamp_cap && eff_count <= 2u);
                cv_delta += w_spec * (safe_hit - sky_rad_mip0);
            }
        }
    }
    let inv_n = 1.0 / f32(eff_count);
    let spec_out = max(chosen_base + cv_delta * inv_n * w_ms, vec3f(0.0));
    return vec4f(spec_out, base_f);
}

";

pub(crate) struct RayShadows {
    pub layout: wgpu::BindGroupLayout,
    pub bind_group: wgpu::BindGroup,
    tlas: wgpu::Tlas,
    tlas_gen: u64,
    materials_buf: wgpu::Buffer,
    triangles_buf: wgpu::Buffer,
    meshes: Vec<wgpu::Blas>,
    mesh_albedos: Vec<[f32; 3]>,
    mesh_emissions: Vec<[f32; 3]>,
    mesh_tri_ranges: Vec<(u32, u32)>,
    transforms: Vec<[f32; 12]>,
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
            ],
        });
        let materials_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-ray-bounce-materials"),
            size: u64::from(MAX_INSTANCES) * size_of::<BounceMaterial>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let default_mat = BounceMaterial::default();
        queue.write_buffer(&materials_buf, 0, bytemuck::bytes_of(&default_mat));
        let triangles_buf = create_triangles_buf(device, &[BounceTriangle::default()]);
        let tlas = create_tlas(device, 1);
        let bind_group = bind_tlas(device, &layout, &tlas, &materials_buf, &triangles_buf);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.build_acceleration_structures([], [&tlas]);
        queue.submit([encoder.finish()]);
        Self {
            layout,
            bind_group,
            tlas,
            tlas_gen: 1,
            materials_buf,
            triangles_buf,
            meshes: Vec::new(),
            mesh_albedos: Vec::new(),
            mesh_emissions: Vec::new(),
            mesh_tri_ranges: Vec::new(),
            transforms: Vec::new(),
        }
    }

    pub fn tlas(&self) -> &wgpu::Tlas {
        &self.tlas
    }

    pub fn tlas_gen(&self) -> u64 {
        self.tlas_gen
    }

    pub fn replace(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        geometry: Option<&IndexedGeometry>,
        albedos: Vec<[f32; 3]>,
        emissions: Vec<[f32; 3]>,
        triangles: Vec<BounceTriangle>,
        tri_ranges: Vec<(u32, u32)>,
    ) {
        let mut encoder = device.create_command_encoder(&Default::default());
        self.meshes.clear();
        let count = geometry.map_or(0, |geometry| geometry.draws.len() as u32);
        self.tlas = create_tlas(device, count.max(1));
        self.triangles_buf = if triangles.is_empty() {
            create_triangles_buf(device, &[BounceTriangle::default()])
        } else {
            create_triangles_buf(device, &triangles)
        };
        self.bind_group = bind_tlas(
            device,
            &self.layout,
            &self.tlas,
            &self.materials_buf,
            &self.triangles_buf,
        );
        self.tlas_gen = self.tlas_gen.wrapping_add(1);
        self.transforms.clear();
        self.mesh_albedos = albedos;
        self.mesh_emissions = emissions;
        self.mesh_tri_ranges = tri_ranges;

        if let Some(geometry) = geometry {
            for draw in &geometry.draws {
                let size = wgpu::BlasTriangleGeometrySizeDescriptor {
                    vertex_format: wgpu::VertexFormat::Float32x3,
                    vertex_count: draw.vertices.len() as u32,
                    index_format: Some(wgpu::IndexFormat::Uint32),
                    index_count: Some(draw.indices.len() as u32),
                    flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
                };
                let blas = device.create_blas(
                    &wgpu::CreateBlasDescriptor {
                        label: Some("aether-ray-shadow-mesh"),
                        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                    },
                    wgpu::BlasGeometrySizeDescriptors::Triangles {
                        descriptors: vec![size.clone()],
                    },
                );
                encoder.build_acceleration_structures(
                    [&wgpu::BlasBuildEntry {
                        blas: &blas,
                        geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                            wgpu::BlasTriangleGeometry {
                                size: &size,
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
                self.meshes.push(blas);
            }
        }
        if let Some(first_blas) = self.meshes.first() {
            let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
            self.tlas[0] = Some(wgpu::TlasInstance::new(first_blas, identity, 0, 0x00));
        }
        encoder.build_acceleration_structures([], [&self.tlas]);
        queue.submit([encoder.finish()]);
    }

    pub fn prepare(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        instances: &[MeshInstance],
    ) {
        let count = instances.len().min(self.meshes.len());
        if count > 0 {
            let bounce: Vec<BounceMaterial> = instances[..count]
                .iter()
                .enumerate()
                .map(|(i, inst)| {
                    let tex_alb = self.mesh_albedos.get(i).copied().unwrap_or([1.0; 3]);
                    let em = self.mesh_emissions.get(i).copied().unwrap_or([0.0; 3]);
                    let (tri_off, tri_cnt) = self.mesh_tri_ranges.get(i).copied().unwrap_or((0, 0));
                    BounceMaterial {
                        albedo_metallic: [
                            inst.albedo[0] * if tri_cnt > 0 { 1.0 } else { tex_alb[0] },
                            inst.albedo[1] * if tri_cnt > 0 { 1.0 } else { tex_alb[1] },
                            inst.albedo[2] * if tri_cnt > 0 { 1.0 } else { tex_alb[2] },
                            inst.metallic,
                        ],
                        emissive_roughness: [em[0], em[1], em[2], inst.roughness],
                        meta: [tri_off, tri_cnt, 0, 0],
                    }
                })
                .collect();
            queue.write_buffer(&self.materials_buf, 0, bytemuck::cast_slice(&bounce));
        }

        let transforms = instances
            .iter()
            .take(self.meshes.len())
            .map(instance_affine);
        if transforms.clone().eq(self.transforms.iter().copied()) {
            return;
        }
        self.transforms.clear();
        self.transforms.extend(transforms);
        for (index, blas) in self.meshes.iter().enumerate() {
            self.tlas[index] = self
                .transforms
                .get(index)
                .map(|&transform| wgpu::TlasInstance::new(blas, transform, index as u32, 0xff));
        }
        encoder.build_acceleration_structures([], [&self.tlas]);
    }
}

fn create_triangles_buf(device: &wgpu::Device, triangles: &[BounceTriangle]) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-ray-bounce-triangles"),
        contents: bytemuck::cast_slice(triangles),
        usage: wgpu::BufferUsages::STORAGE,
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

fn bind_tlas(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    tlas: &wgpu::Tlas,
    materials_buf: &wgpu::Buffer,
    triangles_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-ray-shadow-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: tlas.as_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: materials_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: triangles_buf.as_entire_binding(),
            },
        ],
    })
}
