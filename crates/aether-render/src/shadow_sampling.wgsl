// Receiver side of the raster shadow maps, appended to the PBR shader (group 3).
// Cascaded sun shadows (PCF / PCSS, cascade blending, normal-offset + slope bias), spot/point
// atlas shadows, and screen-space contact shadows from a camera depth copy.

struct ShadowUniforms {
    cascade_vp: array<mat4x4<f32>, 4>,
    // x = split far (view distance), y = texel world size, z = fitted radius, w = depth range (world)
    cascade_info: array<vec4<f32>, 4>,
    // xyz = camera forward, w = sun shadows enabled
    cam_fwd: vec4<f32>,
    // x = cascade count, y = blend fraction, z = filter (0 = PCF 8, 1 = PCF 16, 2 = PCSS), w = contact on
    params: vec4<f32>,
    // x = normal offset (texels), y = constant bias (texels), z = slope scale, w = sun angular tangent
    bias: vec4<f32>,
    // x = near, y = far, z = contact ray length (m), w = thickness (m)
    contact: vec4<f32>,
    // x = atlas size (texels), y = local shadows enabled, z = local tile size, w = unused
    atlas: vec4<f32>,
    local_vp: array<mat4x4<f32>, 64>,
    // atlas uv offset (xy) and scale (zw) of each tile
    local_rect: array<vec4<f32>, 64>,
    // x = first tile, y = tile count (0 = unshadowed, 1 = spot, 6 = point), z = reserved
    local_map: array<vec4<u32>, 128>,
};

@group(3) @binding(0) var<uniform> shadow_u: ShadowUniforms;
@group(3) @binding(1) var shadow_cascades: texture_depth_2d_array;
@group(3) @binding(2) var shadow_atlas: texture_depth_2d;
@group(3) @binding(3) var shadow_cmp: sampler_comparison;
@group(3) @binding(4) var contact_depth: texture_depth_2d;

const SH_POISSON: array<vec2<f32>, 16> = array<vec2<f32>, 16>(
    vec2<f32>(-0.94201624, -0.39906216), vec2<f32>(0.94558609, -0.76890725),
    vec2<f32>(-0.09418410, -0.92938870), vec2<f32>(0.34495938, 0.29387760),
    vec2<f32>(-0.91588581, 0.45771432), vec2<f32>(-0.81544232, -0.87912464),
    vec2<f32>(-0.38277543, 0.27676845), vec2<f32>(0.97484398, 0.75648379),
    vec2<f32>(0.44323325, -0.97511554), vec2<f32>(0.53742981, -0.47373420),
    vec2<f32>(-0.26496911, -0.41893023), vec2<f32>(0.79197514, 0.19090188),
    vec2<f32>(-0.24188840, 0.99706507), vec2<f32>(-0.81409955, 0.91437590),
    vec2<f32>(0.19984126, 0.78641367), vec2<f32>(0.14383161, -0.14100790),
);

fn sh_hash(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

fn sh_rot(angle: f32) -> vec2<f32> {
    return vec2<f32>(cos(angle), sin(angle));
}

fn sh_apply(rot: vec2<f32>, v: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(v.x * rot.x - v.y * rot.y, v.x * rot.y + v.y * rot.x);
}

// Percentage-closer filtering on one cascade layer with `taps` rotated Poisson taps.
fn cascade_pcf(layer: i32, uv: vec2<f32>, z: f32, radius_uv: f32, rot: vec2<f32>, taps: u32) -> f32 {
    var sum = 0.0;
    for (var i = 0u; i < taps; i += 1u) {
        let o = sh_apply(rot, SH_POISSON[i]) * radius_uv;
        sum += textureSampleCompareLevel(shadow_cascades, shadow_cmp, uv + o, layer, z);
    }
    return sum / f32(taps);
}

// Visibility of world position `p` in cascade `c` (1 = lit). Positions outside the map are lit.
fn cascade_visibility(c: u32, p: vec3<f32>, slope: f32, rot: vec2<f32>) -> f32 {
    let info = shadow_u.cascade_info[c];
    let clip = shadow_u.cascade_vp[c] * vec4<f32>(p, 1.0);
    let uv = clip.xy * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5, 0.5);
    if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || clip.z > 1.0 || clip.z < 0.0 {
        return 1.0;
    }
    let dim = f32(textureDimensions(shadow_cascades).x);
    let texel_uv = 1.0 / dim;
    // Constant + slope-scaled depth bias, expressed in world units then converted to depth.
    let bias_world = info.y * (shadow_u.bias.y + shadow_u.bias.z * slope);
    let z = clip.z - bias_world / info.w;
    let layer = i32(c);
    let mode = shadow_u.params.z;
    if mode < 1.5 {
        let taps = select(8u, 16u, mode > 0.5);
        return cascade_pcf(layer, uv, z, 1.6 * texel_uv, rot, taps);
    }
    // PCSS: blocker search sized by the light's angular size, then a penumbra-wide PCF.
    let search_world = shadow_u.bias.w * max(z, 0.02) * info.w;
    let search_texels = clamp(search_world / info.y, 1.5, 28.0);
    var blocker_sum = 0.0;
    var blockers = 0.0;
    let ip = vec2<i32>(uv * dim);
    for (var i = 0u; i < 16u; i += 1u) {
        let o = sh_apply(rot, SH_POISSON[i]) * search_texels;
        let tp = clamp(ip + vec2<i32>(o), vec2<i32>(0), vec2<i32>(i32(dim) - 1));
        let d = textureLoad(shadow_cascades, tp, layer, 0);
        if d < z {
            blocker_sum += d;
            blockers += 1.0;
        }
    }
    if blockers < 0.5 {
        return 1.0;
    }
    let avg = blocker_sum / blockers;
    let penumbra_world = (z - avg) * info.w * shadow_u.bias.w;
    let radius_texels = clamp(penumbra_world / info.y, 1.2, 24.0);
    return cascade_pcf(layer, uv, z, radius_texels * texel_uv, rot, 16u);
}

fn contact_shadow(position: vec3<f32>, normal: vec3<f32>, light: vec3<f32>, screen_xy: vec2<f32>) -> f32 {
    let near = shadow_u.contact.x;
    let far = shadow_u.contact.y;
    let ray_len = shadow_u.contact.z;
    let thick = shadow_u.contact.w;
    let dims = vec2<f32>(textureDimensions(contact_depth));
    let steps = 14u;
    let jitter = sh_hash(screen_xy);
    let origin = position + normal * 0.012;
    var occlusion = 0.0;
    for (var i = 0u; i < steps; i += 1u) {
        let t = (f32(i) + 0.4 + jitter * 0.6) / f32(steps);
        let p = origin + light * (t * t * ray_len + 0.01);
        let clip = frame.view_proj * vec4<f32>(p, 1.0);
        if clip.w <= 0.0 {
            break;
        }
        let ndc = clip.xyz / clip.w;
        let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 {
            break;
        }
        let sd = textureLoad(contact_depth, vec2<i32>(uv * dims), 0);
        let scene_lin = (near * far) / max(far - sd * (far - near), 1.0e-4);
        let diff = clip.w - scene_lin;
        // Occluded when the scene surface is in front of the ray but not by more than `thick`.
        if diff > 0.004 * clip.w && diff < thick * (1.0 + 0.05 * clip.w) {
            occlusion = max(occlusion, 1.0 - t * 0.35);
        }
    }
    return 1.0 - occlusion;
}

fn sun_visibility(position: vec3<f32>, normal: vec3<f32>, light: vec3<f32>, screen_xy: vec2<f32>) -> f32 {
    let n_dot_l = dot(normal, light);
    if n_dot_l <= 0.0 {
        return 0.0;
    }
    var vis = 1.0;
    let count = u32(shadow_u.params.x);
    if shadow_u.cam_fwd.w > 0.5 && count > 0u {
        let view_depth = dot(position - frame.camera_pos.xyz, shadow_u.cam_fwd.xyz);
        // Cascade selection with a blend band at the far edge of each cascade.
        var c = 0u;
        var start = 0.0;
        for (var i = 0u; i < count; i += 1u) {
            c = i;
            if view_depth <= shadow_u.cascade_info[i].x {
                break;
            }
            start = shadow_u.cascade_info[i].x;
        }
        let far_edge = shadow_u.cascade_info[c].x;
        let band = max((far_edge - start) * shadow_u.params.y, 1.0e-3);
        let blend = select(0.0, clamp((view_depth - (far_edge - band)) / band, 0.0, 1.0), c + 1u < count);
        let slope = clamp(sqrt(max(1.0 - n_dot_l * n_dot_l, 0.0)) / max(n_dot_l, 0.1), 0.0, 6.0);
        let rot = sh_rot(sh_hash(screen_xy) * 6.2831853);
        let info = shadow_u.cascade_info[c];
        let off = normal * (info.y * shadow_u.bias.x * (0.35 + slope * 0.5));
        vis = cascade_visibility(c, position + off, slope, rot);
        if blend > 0.0 {
            let info2 = shadow_u.cascade_info[c + 1u];
            let off2 = normal * (info2.y * shadow_u.bias.x * (0.35 + slope * 0.5));
            vis = mix(vis, cascade_visibility(c + 1u, position + off2, slope, rot), blend);
        }
    }
    if shadow_u.params.w > 0.5 && vis > 0.01 {
        vis = min(vis, contact_shadow(position, normal, light, screen_xy));
    }
    return vis;
}

fn local_shadow_ray_budget() -> u32 {
    return 1024u;
}

fn local_shadow_visibility(li: u32, position: vec3<f32>, geometric: vec3<f32>, to_light: vec3<f32>, max_dist: f32) -> f32 {
    if shadow_u.atlas.y < 0.5 || li >= 128u {
        return 1.0;
    }
    let m = shadow_u.local_map[li];
    if m.y == 0u {
        return 1.0;
    }
    var tile = m.x;
    if m.y == 6u {
        let d = -to_light;
        let a = abs(d);
        var face = 0u;
        if a.x >= a.y && a.x >= a.z {
            face = select(1u, 0u, d.x > 0.0);
        } else if a.y >= a.z {
            face = select(3u, 2u, d.y > 0.0);
        } else {
            face = select(5u, 4u, d.z > 0.0);
        }
        tile = tile + face;
    }
    let rect = shadow_u.local_rect[tile];
    let tile_texels = shadow_u.atlas.z;
    let n_dot_l = max(dot(geometric, to_light), 0.0);
    let slope = clamp(sqrt(max(1.0 - n_dot_l * n_dot_l, 0.0)) / max(n_dot_l, 0.15), 0.0, 5.0);
    // World size of one tile texel at this distance (about 90 degrees per face).
    let texel_world = 2.0 * max(max_dist, 0.1) / tile_texels;
    let p = position + geometric * (texel_world * (1.2 + slope * 0.8)) + to_light * (texel_world * 0.9 + 0.01);
    let clip = shadow_u.local_vp[tile] * vec4<f32>(p, 1.0);
    if clip.w <= 0.0 {
        return 1.0;
    }
    let ndc = clip.xyz / clip.w;
    if ndc.z > 1.0 || ndc.z < 0.0 {
        return 1.0;
    }
    let local_uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let atlas_px = shadow_u.atlas.x;
    let pad = 2.5 / atlas_px;
    let lo = rect.xy + vec2<f32>(pad);
    let hi = rect.xy + rect.zw - vec2<f32>(pad);
    let rot = sh_rot(sh_hash(position.xz * 91.7 + position.y * 13.3) * 6.2831853);
    let texel_uv = 1.0 / atlas_px;
    var sum = 0.0;
    for (var i = 0u; i < 12u; i += 1u) {
        let o = sh_apply(rot, SH_POISSON[i]) * (1.5 * texel_uv);
        let uv = clamp(rect.xy + local_uv * rect.zw + o, lo, hi);
        sum += textureSampleCompareLevel(shadow_atlas, shadow_cmp, uv, ndc.z);
    }
    return sum / 12.0;
}
