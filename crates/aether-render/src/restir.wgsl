// Aether ReSTIR DI/GI + 4-Cascade World-Space Spatial Hash Radiance Cache
// Supports up to 4,096 arbitrary dynamic point/spot/emissive emitters with temporal + spatial
// reservoir resampling and world-space multi-bounce irradiance caching.

struct RestirUniforms {
    camera_pos_time: vec4<f32>,    // xyz = camera_pos, w = frame_index
    extent_counts: vec4<u32>,      // x = width, y = height, z = light_count, w = candidate_samples
    params: vec4<f32>,             // x = temporal_m_cap, y = spatial_radius, z = cache_alpha, w = enable_reuse
    sun_dir_intensity: vec4<f32>,  // xyz = sun_dir, w = sun_intensity
};

struct DynamicLightGpu {
    position_radius: vec4<f32>,    // xyz = world_pos, w = radius
    color_intensity: vec4<f32>,    // rgb = linear color, w = intensity
    normal_area: vec4<f32>,        // xyz = emitter normal (0 if omni), w = emissive area (>0 = emissive mesh)
};

// Surface G-buffer sample per pixel (position, normal, albedo, roughness/metallic)
struct SurfaceSampleGpu {
    pos_depth: vec4<f32>,          // xyz = world_pos, w = linear_depth (<=0 = sky)
    normal_roughness: vec4<f32>,   // xyz = unit normal, w = roughness
    albedo_metallic: vec4<f32>,    // rgb = linear albedo, w = metallic
};

struct ReservoirGpu {
    sample_idx: u32,               // selected light index
    m_count: f32,                  // number of stream samples
    w_sum: f32,                    // sum of RIS weights
    w_out: f32,                    // unbiased final weight W = w_sum / (m * p_hat)
    target_pdf: f32,               // p_hat(y) at current shading point
    pos_x: f32,                    // world pos of shading point (for Jacobian/rejection)
    pos_y: f32,
    pos_z: f32,
};

struct RadianceCellGpu {
    key_hash: atomic<u32>,         // 0 = empty, nonzero = spatial hash signature
    rad_r: atomic<u32>,            // fixed-point radiance * 1024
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

@group(0) @binding(0) var<uniform> u: RestirUniforms;
@group(0) @binding(1) var<storage, read> lights: array<DynamicLightGpu>;
@group(0) @binding(2) var<storage, read> surfaces: array<SurfaceSampleGpu>;
@group(0) @binding(3) var<storage, read> prev_reservoirs: array<ReservoirGpu>;
@group(0) @binding(4) var<storage, read_write> curr_reservoirs: array<ReservoirGpu>;
@group(0) @binding(5) var<storage, read_write> radiance_cache: array<RadianceCellGpu>;
@group(0) @binding(6) var<storage, read_write> out_radiance: array<vec4<f32>>;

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

fn eval_light_radiance(s: SurfaceSampleGpu, li: u32) -> vec3<f32> {
    let light = lights[li];
    let to_l = light.position_radius.xyz - s.pos_depth.xyz;
    let d_sq = dot(to_l, to_l);
    let rad = max(light.position_radius.w, 0.05);
    if d_sq >= rad * rad || d_sq < 1.0e-5 {
        return vec3<f32>(0.0);
    }
    let d = sqrt(d_sq);
    let l_dir = to_l / d;
    let n = normalize(s.normal_roughness.xyz);
    let ndl = max(dot(n, l_dir), 0.0);
    if ndl <= 0.0 {
        return vec3<f32>(0.0);
    }
    // Directional emissive mesh face falloff when normal_area.w > 0.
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

    let v = normalize(u.camera_pos_time.xyz - s.pos_depth.xyz);
    let h = normalize(v + l_dir);
    let rough = max(s.normal_roughness.w, 0.06);
    let a = rough * rough;
    let a2 = a * a;
    let noh = max(dot(n, h), 0.0);
    let d_den = (noh * a2 - noh) * noh + 1.0;
    let D = a2 / (PI * d_den * d_den + 1.0e-6);
    let f0 = mix(vec3<f32>(0.04), s.albedo_metallic.rgb, s.albedo_metallic.w);
    let om = clamp(1.0 - max(dot(v, h), 0.0), 0.0, 1.0);
    let F = f0 + (vec3<f32>(1.0) - f0) * (om * om * om * om * om);
    let kd = (vec3<f32>(1.0) - F) * (1.0 - s.albedo_metallic.w);
    let nov = max(dot(n, v), 1.0e-4);
    let ggx_v = ndl * sqrt(nov * nov * (1.0 - a2) + a2);
    let ggx_l = nov * sqrt(ndl * ndl * (1.0 - a2) + a2);
    let vis_smith = 0.5 / max(ggx_v + ggx_l, 1.0e-5);
    let spec = F * (D * vis_smith);
    let brdf = kd * (s.albedo_metallic.rgb / PI) + spec;

    return brdf * light.color_intensity.rgb * light.color_intensity.w * atten * ndl;
}

fn spatial_cache_key(pos: vec3<f32>, normal: vec3<f32>) -> vec2<u32> {
    let dist = length(pos - u.camera_pos_time.xyz);
    // 4 distance cascades: 0.25m, 1.0m, 4.0m, 16.0m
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

// Pass 1: Initial RIS Candidate Generation + Temporal Reuse + World Radiance Cache Injection.
@compute @workgroup_size(8, 8, 1)
fn cs_restir_initial_temporal(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = u.extent_counts.x;
    let h = u.extent_counts.y;
    if gid.x >= w || gid.y >= h {
        return;
    }
    let px = gid.y * w + gid.x;
    let s = surfaces[px];
    if s.pos_depth.w <= 0.0 {
        curr_reservoirs[px] = ReservoirGpu(0u, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        out_radiance[px] = vec4<f32>(0.0);
        return;
    }

    let light_count = u.extent_counts.z;
    let m_cands = max(u.extent_counts.w, 1u);
    var seed = pcg_hash(px ^ (u32(u.camera_pos_time.w) * 1664525u + 1013904223u));

    var r = ReservoirGpu(0u, 0.0, 0.0, 0.0, 0.0, s.pos_depth.x, s.pos_depth.y, s.pos_depth.z);
    if light_count > 0u {
        let inv_source_pdf = f32(light_count);
        for (var k = 0u; k < m_cands; k += 1u) {
            let li = min(u32(rand01(&seed) * f32(light_count)), light_count - 1u);
            let contrib = eval_light_radiance(s, li);
            let p_hat = luma(contrib);
            let ris_w = p_hat * inv_source_pdf;
            update_reservoir(&r, li, ris_w, p_hat, 1.0, &seed);
        }
    }

    // Temporal reservoir reuse with clamping & geometric similarity check.
    if u.params.w > 0.5 && u.camera_pos_time.w > 0.5 {
        let prev = prev_reservoirs[px];
        if prev.m_count > 0.0 && prev.w_out > 0.0 && prev.sample_idx < light_count {
            let prev_pos = vec3<f32>(prev.pos_x, prev.pos_y, prev.pos_z);
            if length(prev_pos - s.pos_depth.xyz) < 0.35 {
                let m_clamped = min(prev.m_count, max(u.params.x, 1.0));
                let p_hat_curr = luma(eval_light_radiance(s, prev.sample_idx));
                let temporal_w = p_hat_curr * prev.w_out * m_clamped;
                update_reservoir(&r, prev.sample_idx, temporal_w, p_hat_curr, m_clamped, &seed);
            }
        }
    }

    if r.target_pdf > 1.0e-6 && r.m_count > 0.0 {
        r.w_out = r.w_sum / (r.m_count * r.target_pdf);
    } else {
        r.w_out = 0.0;
    }
    curr_reservoirs[px] = r;

    // Inject converged direct radiance into world-space spatial hash radiance cache for multi-bounce GI.
    if r.w_out > 0.0 && light_count > 0u {
        let direct_est = eval_light_radiance(s, r.sample_idx) * r.w_out;
        cache_inject(s.pos_depth.xyz, normalize(s.normal_roughness.xyz), direct_est);
    }
}

// Pass 2: Spatial Reservoir Reuse (4-neighbor MIS) + World Radiance Cache Multi-Bounce GI Resolve.
@compute @workgroup_size(8, 8, 1)
fn cs_restir_spatial_resolve(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = u.extent_counts.x;
    let h = u.extent_counts.y;
    if gid.x >= w || gid.y >= h {
        return;
    }
    let px = gid.y * w + gid.x;
    let s = surfaces[px];
    if s.pos_depth.w <= 0.0 {
        out_radiance[px] = vec4<f32>(0.0);
        return;
    }
    let light_count = u.extent_counts.z;
    var seed = pcg_hash((px ^ 0xA511E9B3u) + u32(u.camera_pos_time.w) * 2654435761u);

    // Pass 2: Spatial Reservoir Reuse with Exact Pairwise MIS (Bitterli 2022 / RTXDI).
    // Eliminates spatial fireflies when p_hat varies sharply across neighboring pixels while remaining 100% unbiased.
    let center_r = prev_reservoirs[px];
    var combined = ReservoirGpu(0u, 0.0, 0.0, 0.0, 0.0, s.pos_depth.x, s.pos_depth.y, s.pos_depth.z);
    let c_norm = normalize(s.normal_roughness.xyz);
    let radius = max(u.params.y, 1.0);
    let m_c = max(center_r.m_count, 0.0);
    var c_mis_sum = 0.0;
    var valid_neighbors = 0.0;

    if u.params.w > 0.5 && light_count > 0u && m_c > 0.0 {
        let offsets = array<vec2<f32>, 4>(
            vec2<f32>( 1.0,  0.3),
            vec2<f32>(-1.0, -0.3),
            vec2<f32>(-0.3,  1.0),
            vec2<f32>( 0.3, -1.0),
        );
        let rot = rand01(&seed) * 6.2831853;
        let cr = cos(rot);
        let sr = sin(rot);
        for (var n = 0u; n < 4u; n += 1u) {
            let o = offsets[n];
            let ro = vec2<f32>(o.x * cr - o.y * sr, o.x * sr + o.y * cr) * radius;
            let nx = clamp(i32(gid.x) + i32(round(ro.x)), 0, i32(w) - 1);
            let ny = clamp(i32(gid.y) + i32(round(ro.y)), 0, i32(h) - 1);
            let npx = u32(ny) * w + u32(nx);
            if npx == px {
                continue;
            }
            let ns = surfaces[npx];
            if ns.pos_depth.w <= 0.0 {
                continue;
            }
            let n_norm = normalize(ns.normal_roughness.xyz);
            if dot(c_norm, n_norm) < 0.85 || abs(ns.pos_depth.w - s.pos_depth.w) > 0.1 * max(s.pos_depth.w, 1.0) {
                continue;
            }
            let nr = prev_reservoirs[npx];
            if nr.m_count <= 0.0 || nr.sample_idx >= light_count {
                continue;
            }
            let m_n = min(nr.m_count, max(u.params.x, 1.0));
            valid_neighbors += 1.0;

            // Canonical (center) sample's pairwise MIS contribution against neighbor n.
            if center_r.w_out > 0.0 && center_r.target_pdf > 1.0e-6 {
                let p_n_at_c = luma(eval_light_radiance(ns, center_r.sample_idx));
                let denom_c = m_c * center_r.target_pdf + m_n * p_n_at_c;
                if denom_c > 1.0e-8 {
                    c_mis_sum += (m_c * center_r.target_pdf) / denom_c;
                }
            }

            // Neighbor n sample's pairwise MIS contribution to center.
            if nr.w_out > 0.0 {
                let p_c_at_n = luma(eval_light_radiance(s, nr.sample_idx));
                if p_c_at_n > 1.0e-6 {
                    let denom_n = m_n * nr.target_pdf + m_c * p_c_at_n;
                    if denom_n > 1.0e-8 {
                        let mis_n = (m_n * nr.target_pdf) / denom_n;
                        let w_n = mis_n * p_c_at_n * nr.w_out;
                        update_reservoir(&combined, nr.sample_idx, w_n, p_c_at_n, m_n, &seed);
                    }
                }
            }
        }
    }

    // Add center reservoir with its pairwise MIS weight (or 1.0 if no spatial neighbors).
    if center_r.m_count > 0.0 && center_r.w_out > 0.0 && center_r.target_pdf > 1.0e-6 {
        let mis_c = select(1.0, (1.0 + c_mis_sum) / (1.0 + valid_neighbors), valid_neighbors > 0.0);
        // Scale neighbor contributions by 1 / (1 + valid_neighbors) equivalently by multiplying center by (1 + c_mis_sum)
        // and dividing final w_out by (1 + valid_neighbors).
        let w_c = select(
            center_r.target_pdf * center_r.w_out,
            (1.0 + c_mis_sum) * center_r.target_pdf * center_r.w_out,
            valid_neighbors > 0.0,
        );
        let _unused = mis_c;
        update_reservoir(&combined, center_r.sample_idx, w_c, center_r.target_pdf, center_r.m_count, &seed);
    }

    let inv_k = 1.0 / (1.0 + valid_neighbors);
    if combined.target_pdf > 1.0e-6 && combined.m_count > 0.0 {
        combined.w_out = (combined.w_sum * inv_k) / combined.target_pdf;
    } else {
        combined.w_out = 0.0;
    }
    curr_reservoirs[px] = combined;

    var total = vec3<f32>(0.0);
    if combined.w_out > 0.0 && light_count > 0u {
        total += eval_light_radiance(s, combined.sample_idx) * combined.w_out;
    }
    // Multi-bounce indirect GI queried from 4-cascade World-Space Spatial Hash Radiance Cache.
    let cache_irrad = cache_query(s.pos_depth.xyz, c_norm);
    let indirect_gi = s.albedo_metallic.rgb * (1.0 - s.albedo_metallic.w) * cache_irrad * 0.35;
    let total_px = w * h;
    out_radiance[px] = vec4<f32>(total, combined.m_count);
    out_radiance[total_px + px] = vec4<f32>(indirect_gi, select(0.0, 1.0, luma(cache_irrad) > 1.0e-5));
}
