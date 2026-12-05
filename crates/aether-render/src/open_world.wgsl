// Aether Open-World GPU Renderer:
// - Camera-relative 8-layer CDLOD terrain with directional shadow map & aerial perspective
// - GPU-instanced conifer forest (LOD0, LOD1, Stumps, Saplings) + cross-card Impostors past 150 m
// - Far HLOD proxies & tall landmarks visible at 7+ km

struct OpenWorldUniforms {
    view_proj: mat4x4<f32>,
    shadow_vp: mat4x4<f32>,
    camera_mod_time: vec4<f32>,     // xyz = camera world pos mod 512 (noise stability), w = time_s
    light_dir_intensity: vec4<f32>, // xyz = dir toward sun, w = intensity
    light_color_haze: vec4<f32>,    // rgb = sun color, w = aerial haze scale
    wind_params: vec4<f32>,         // xy = wind dir xz, z = wind speed, w = max_impostor_dist
    sky_horizon_bias: vec4<f32>,    // rgb = horizon haze color, w = shadow bias
    layer_palette: array<vec4<f32>, 8>, // rgb = albedo, a = roughness
};

@group(0) @binding(0) var<uniform> u: OpenWorldUniforms;
@group(0) @binding(1) var shadow_tex: texture_depth_2d;
@group(0) @binding(2) var shadow_samp: sampler_comparison;
// Shared shadow pass light-VP uniform supplied by the caller (e.g. teamwork CSM pass).
@group(1) @binding(0) var<uniform> shared_light_vp: mat4x4<f32>;

struct WorldFsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
};

struct WorldTemporalOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
};

fn aces_tonemap(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn hash21(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u2 = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u2.x), mix(c, d, u2.x), u2.y);
}

fn sample_shadow_pcf(pos_rel: vec3<f32>) -> f32 {
    let sc = u.shadow_vp * vec4<f32>(pos_rel, 1.0);
    if sc.w <= 0.0001 {
        return 1.0;
    }
    let ndc = sc.xyz / sc.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if uv.x < 0.01 || uv.x > 0.99 || uv.y < 0.01 || uv.y > 0.99 || ndc.z <= 0.0 || ndc.z >= 1.0 {
        return 1.0;
    }
    let bias = u.sky_horizon_bias.w;
    let z = clamp(ndc.z - bias, 0.0, 1.0);
    let texel = vec2<f32>(1.0 / 2048.0, 1.0 / 2048.0);
    var sum = 0.0;
    sum += textureSampleCompare(shadow_tex, shadow_samp, uv + vec2<f32>(-texel.x, -texel.y), z);
    sum += textureSampleCompare(shadow_tex, shadow_samp, uv + vec2<f32>( texel.x, -texel.y), z);
    sum += textureSampleCompare(shadow_tex, shadow_samp, uv + vec2<f32>(-texel.x,  texel.y), z);
    sum += textureSampleCompare(shadow_tex, shadow_samp, uv + vec2<f32>( texel.x,  texel.y), z);
    return sum * 0.25;
}

fn apply_aerial_perspective(hdr: vec3<f32>, dist_m: f32, haze_scale: f32) -> vec3<f32> {
    let fog_t = 1.0 - exp(-dist_m * haze_scale);
    let clamped = clamp(fog_t, 0.0, 0.68);
    return mix(hdr, u.sky_horizon_bias.rgb, clamped);
}

// ============================================================================
// 1. Camera-Relative 8-Layer CDLOD Terrain
// ============================================================================

struct TerrainVsIn {
    @location(0) pos_rel: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) w03: vec4<f32>,
    @location(3) w47: vec4<f32>,
};

struct TerrainVsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) pos_rel: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) w03: vec4<f32>,
    @location(3) w47: vec4<f32>,
};

@vertex
fn vs_terrain_shadow(in: TerrainVsIn) -> @builtin(position) vec4<f32> {
    return shared_light_vp * vec4<f32>(in.pos_rel, 1.0);
}

@vertex
fn vs_terrain(in: TerrainVsIn) -> TerrainVsOut {
    var out: TerrainVsOut;
    out.clip = u.view_proj * vec4<f32>(in.pos_rel, 1.0);
    out.pos_rel = in.pos_rel;
    out.normal = normalize(in.normal);
    out.w03 = in.w03;
    out.w47 = in.w47;
    return out;
}

fn shade_terrain(in: TerrainVsOut) -> WorldTemporalOut {
    let n = normalize(in.normal);
    let w03 = max(in.w03, vec4<f32>(0.0));
    let w47 = max(in.w47, vec4<f32>(0.0));
    let wsum = max(dot(w03, vec4<f32>(1.0)) + dot(w47, vec4<f32>(1.0)), 0.0001);
    let a03 = w03 / wsum;
    let a47 = w47 / wsum;

    var albedo = vec3<f32>(0.0);
    var roughness = 0.0;
    albedo += u.layer_palette[0].rgb * a03.x; roughness += u.layer_palette[0].a * a03.x;
    albedo += u.layer_palette[1].rgb * a03.y; roughness += u.layer_palette[1].a * a03.y;
    albedo += u.layer_palette[2].rgb * a03.z; roughness += u.layer_palette[2].a * a03.z;
    albedo += u.layer_palette[3].rgb * a03.w; roughness += u.layer_palette[3].a * a03.w;
    albedo += u.layer_palette[4].rgb * a47.x; roughness += u.layer_palette[4].a * a47.x;
    albedo += u.layer_palette[5].rgb * a47.y; roughness += u.layer_palette[5].a * a47.y;
    albedo += u.layer_palette[6].rgb * a47.z; roughness += u.layer_palette[6].a * a47.z;
    albedo += u.layer_palette[7].rgb * a47.w; roughness += u.layer_palette[7].a * a47.w;

    let world_xz = in.pos_rel.xz + u.camera_mod_time.xz;
    let detail = value_noise(world_xz * 0.25) * 0.16 + value_noise(world_xz * 1.4) * 0.08 - 0.12;
    albedo = clamp(albedo * (1.0 + detail * 0.65), vec3<f32>(0.02), vec3<f32>(0.98));

    let l = normalize(u.light_dir_intensity.xyz);
    let v = normalize(-in.pos_rel);
    let h_vec = normalize(v + l);
    let ndl = max(dot(n, l), 0.0);
    let ndh = max(dot(n, h_vec), 0.0);
    let shadow = sample_shadow_pcf(in.pos_rel);

    let sun_rad = u.light_color_haze.rgb * max(u.light_dir_intensity.w, 0.2);
    let diff = albedo * (ndl / 3.14159265) * sun_rad * shadow;
    let spec_pow = mix(56.0, 6.0, clamp(roughness, 0.05, 1.0));
    let spec = vec3<f32>(0.04) * pow(ndh, spec_pow) * sun_rad * ndl * shadow;
    let sky_hemi = mix(vec3<f32>(0.09, 0.08, 0.07), vec3<f32>(0.24, 0.32, 0.44), n.y * 0.5 + 0.5);
    let lit = diff + spec + albedo * sky_hemi;
    let dist = length(in.pos_rel);
    let hdr = apply_aerial_perspective(lit, dist, u.light_color_haze.w);

    var out: WorldTemporalOut;
    out.color = vec4<f32>(aces_tonemap(hdr), 1.0);
    out.aux = vec4<f32>(n * 0.5 + 0.5, roughness);
    out.hdr = vec4<f32>(hdr, 1.0);
    out.motion = vec2<f32>(0.0);
    return out;
}

@fragment
fn fs_terrain(in: TerrainVsOut) -> WorldFsOut {
    let s = shade_terrain(in);
    return WorldFsOut(s.color, s.aux);
}

@fragment
fn fs_terrain_temporal(in: TerrainVsOut) -> WorldTemporalOut {
    return shade_terrain(in);
}

// ============================================================================
// 2. Instanced 3D Trees (LOD0, LOD1, Stumps, Saplings) with Wind & Shadows
// ============================================================================

struct TreeVertIn {
    @location(0) local_pos: vec3<f32>,
    @location(1) local_normal: vec3<f32>,
    @location(2) vert_color: vec3<f32>,
    @location(3) wind_weight: f32,
};

struct TreeInstIn {
    @location(4) pos_rel_scale: vec4<f32>, // xyz = camera-relative base pos, w = scale
    @location(5) yaw_phase_color: vec4<f32>, // x = yaw, y = wind_phase, z = height_mul, w = tint
};

struct TreeVsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) pos_rel: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
};

fn eval_tree_pos(v: TreeVertIn, inst: TreeInstIn) -> vec3<f32> {
    let ca = cos(inst.yaw_phase_color.x);
    let sa = sin(inst.yaw_phase_color.x);
    let sc = inst.pos_rel_scale.w;
    let hm = max(inst.yaw_phase_color.z, 0.05);
    let rx = (v.local_pos.x * ca - v.local_pos.z * sa) * sc;
    let rz = (v.local_pos.x * sa + v.local_pos.z * ca) * sc;
    let ry = v.local_pos.y * sc * hm;

    let t = u.camera_mod_time.w;
    let wdir = u.wind_params.xy;
    let wspd = u.wind_params.z;
    let ph = inst.yaw_phase_color.y + dot(inst.pos_rel_scale.xz, vec2<f32>(0.08, 0.07));
    let sway = (sin(t * 2.1 + ph) * 0.65 + sin(t * 4.7 + ph * 1.6) * 0.35) * wspd * 0.045;
    let bend = sway * v.wind_weight * v.wind_weight * sc;

    return inst.pos_rel_scale.xyz + vec3<f32>(rx + wdir.x * bend, ry, rz + wdir.y * bend);
}

@vertex
fn vs_tree_shadow(v: TreeVertIn, inst: TreeInstIn) -> @builtin(position) vec4<f32> {
    let p = eval_tree_pos(v, inst);
    return shared_light_vp * vec4<f32>(p, 1.0);
}

@vertex
fn vs_tree(v: TreeVertIn, inst: TreeInstIn) -> TreeVsOut {
    let p = eval_tree_pos(v, inst);
    let ca = cos(inst.yaw_phase_color.x);
    let sa = sin(inst.yaw_phase_color.x);
    let rn = normalize(vec3<f32>(
        v.local_normal.x * ca - v.local_normal.z * sa,
        v.local_normal.y,
        v.local_normal.x * sa + v.local_normal.z * ca,
    ));
    var out: TreeVsOut;
    out.clip = u.view_proj * vec4<f32>(p, 1.0);
    out.pos_rel = p;
    out.normal = rn;
    out.color = v.vert_color * inst.yaw_phase_color.w;
    return out;
}

fn shade_tree(in: TreeVsOut) -> WorldTemporalOut {
    let n = normalize(in.normal);
    let l = normalize(u.light_dir_intensity.xyz);
    let v = normalize(-in.pos_rel);
    let ndl = clamp((dot(n, l) + 0.35) / 1.35, 0.0, 1.0);
    let shadow = sample_shadow_pcf(in.pos_rel);
    let backlit = pow(clamp(dot(v, -l), 0.0, 1.0), 3.0) * 0.25 * shadow;
    let sun_rad = u.light_color_haze.rgb * max(u.light_dir_intensity.w, 0.2);
    let sky_amb = vec3<f32>(0.15, 0.21, 0.28);
    let lit = in.color * ((ndl * shadow + backlit) * sun_rad * 0.55 + sky_amb);
    let hdr = apply_aerial_perspective(lit, length(in.pos_rel), u.light_color_haze.w);

    var out: WorldTemporalOut;
    out.color = vec4<f32>(aces_tonemap(hdr), 1.0);
    out.aux = vec4<f32>(n * 0.5 + 0.5, 0.78);
    out.hdr = vec4<f32>(hdr, 1.0);
    out.motion = vec2<f32>(0.0);
    return out;
}

@fragment
fn fs_tree(in: TreeVsOut) -> WorldFsOut {
    let s = shade_tree(in);
    return WorldFsOut(s.color, s.aux);
}

@fragment
fn fs_tree_temporal(in: TreeVsOut) -> WorldTemporalOut {
    return shade_tree(in);
}

// ============================================================================
// 3. Distant Forest Cross-Card Impostors (past ~150 m)
// ============================================================================

struct ImpostorVsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) pos_rel: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec3<f32>,
    @location(3) fade: f32,
};

@vertex
fn vs_impostor(@builtin(vertex_index) vi: u32, inst: TreeInstIn) -> ImpostorVsOut {
    let quad_idx = vi / 6u;
    let corner = vi % 6u;
    var uv = vec2<f32>(0.0);
    switch corner {
        case 0u: { uv = vec2<f32>(0.0, 0.0); }
        case 1u: { uv = vec2<f32>(1.0, 0.0); }
        case 2u: { uv = vec2<f32>(1.0, 1.0); }
        case 3u: { uv = vec2<f32>(0.0, 0.0); }
        case 4u: { uv = vec2<f32>(1.0, 1.0); }
        default: { uv = vec2<f32>(0.0, 1.0); }
    }
    let angle = inst.yaw_phase_color.x + f32(quad_idx) * 1.5707963;
    let ca = cos(angle);
    let sa = sin(angle);
    let sc = inst.pos_rel_scale.w;
    let h_m = max(inst.yaw_phase_color.z, 1.0) * sc;
    let w_m = 3.4 * sc;
    let lx = (uv.x - 0.5) * w_m;
    let ly = uv.y * h_m;

    let t = u.camera_mod_time.w;
    let ph = inst.yaw_phase_color.y;
    let bend = sin(t * 1.9 + ph) * u.wind_params.z * 0.03 * uv.y * uv.y * sc;
    let p = inst.pos_rel_scale.xyz + vec3<f32>(lx * ca + u.wind_params.x * bend, ly, lx * sa + u.wind_params.y * bend);

    let dist = length(p);
    let max_d = max(u.wind_params.w, 250.0);
    let fade = 1.0 - smoothstep(max_d * 0.78, max_d, dist);

    var out: ImpostorVsOut;
    out.clip = u.view_proj * vec4<f32>(p, 1.0);
    out.pos_rel = p;
    out.uv = uv;
    out.color = vec3<f32>(0.10, 0.22, 0.11) * inst.yaw_phase_color.w;
    out.fade = fade;
    return out;
}

fn shade_impostor(in: ImpostorVsOut) -> WorldTemporalOut {
    if in.fade < 0.05 {
        discard;
    }
    let x = abs(in.uv.x - 0.5) * 2.0; // 0 at center, 1 at edge
    let y = in.uv.y;
    // Conifer silhouette: trunk at bottom, tapered tiered cone above y=0.14.
    let is_trunk = y < 0.18 && x < 0.14;
    let tier = fract(y * 4.5);
    let cone_width = clamp((1.0 - y) * 1.05 + tier * 0.16, 0.0, 1.0);
    let is_canopy = y >= 0.14 && x <= cone_width;
    if !is_trunk && !is_canopy {
        discard;
    }
    let base_col = select(in.color * mix(0.72, 1.22, y), vec3<f32>(0.22, 0.15, 0.09), is_trunk);
    let l = normalize(u.light_dir_intensity.xyz);
    let fake_n = normalize(vec3<f32>((in.uv.x - 0.5) * 1.2, 0.55, 0.4));
    let ndl = clamp((dot(fake_n, l) + 0.4) / 1.4, 0.0, 1.0);
    let sun_rad = u.light_color_haze.rgb * max(u.light_dir_intensity.w, 0.2);
    let lit = base_col * (ndl * sun_rad * 0.50 + vec3<f32>(0.14, 0.20, 0.26));
    let hdr = apply_aerial_perspective(lit, length(in.pos_rel), u.light_color_haze.w);

    var out: WorldTemporalOut;
    out.color = vec4<f32>(aces_tonemap(hdr), 1.0);
    out.aux = vec4<f32>(fake_n * 0.5 + 0.5, 0.85);
    out.hdr = vec4<f32>(hdr, 1.0);
    out.motion = vec2<f32>(0.0);
    return out;
}

@fragment
fn fs_impostor(in: ImpostorVsOut) -> WorldFsOut {
    let s = shade_impostor(in);
    return WorldFsOut(s.color, s.aux);
}

@fragment
fn fs_impostor_temporal(in: ImpostorVsOut) -> WorldTemporalOut {
    return shade_impostor(in);
}

// ============================================================================
// 4. Far HLOD Proxies & Tall Landmarks (visible at 7+ km)
// ============================================================================

struct LandmarkVsIn {
    @location(0) pos_rel: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
};

struct LandmarkVsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) pos_rel: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
};

@vertex
fn vs_landmark_shadow(in: LandmarkVsIn) -> @builtin(position) vec4<f32> {
    return shared_light_vp * vec4<f32>(in.pos_rel, 1.0);
}

@vertex
fn vs_landmark(in: LandmarkVsIn) -> LandmarkVsOut {
    var out: LandmarkVsOut;
    out.clip = u.view_proj * vec4<f32>(in.pos_rel, 1.0);
    out.pos_rel = in.pos_rel;
    out.normal = normalize(in.normal);
    out.color = in.color;
    return out;
}

fn shade_landmark(in: LandmarkVsOut) -> WorldTemporalOut {
    let n = normalize(in.normal);
    let l = normalize(u.light_dir_intensity.xyz);
    let ndl = max(dot(n, l), 0.0);
    let sun_rad = u.light_color_haze.rgb * max(u.light_dir_intensity.w, 0.2);
    let sky_hemi = mix(vec3<f32>(0.10, 0.11, 0.13), vec3<f32>(0.26, 0.34, 0.46), n.y * 0.5 + 0.5);
    let lit = in.color * (ndl * sun_rad * 0.65 + sky_hemi);
    // Keep tall landmarks readable at 7-10 km with slightly lighter aerial perspective.
    let hdr = apply_aerial_perspective(lit, length(in.pos_rel), u.light_color_haze.w * 0.55);

    var out: WorldTemporalOut;
    out.color = vec4<f32>(aces_tonemap(hdr), 1.0);
    out.aux = vec4<f32>(n * 0.5 + 0.5, 0.55);
    out.hdr = vec4<f32>(hdr, 1.0);
    out.motion = vec2<f32>(0.0);
    return out;
}

@fragment
fn fs_landmark(in: LandmarkVsOut) -> WorldFsOut {
    let s = shade_landmark(in);
    return WorldFsOut(s.color, s.aux);
}

@fragment
fn fs_landmark_temporal(in: LandmarkVsOut) -> WorldTemporalOut {
    return shade_landmark(in);
}
