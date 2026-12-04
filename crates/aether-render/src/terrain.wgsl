// Aether Terrain Clipmap (4-layer Auto-Splat PBR) + GPU-Instanced Wind Foliage

struct TerrainUniforms {
    view_proj: mat4x4<f32>,
    camera_pos_time: vec4<f32>,   // xyz = eye, w = time_s
    light_dir_intensity: vec4<f32>,
    light_color_height: vec4<f32>, // rgb = sun color, w = height_scale
    wind_params: vec4<f32>,        // xy = wind_dir, z = wind_strength, w = fade_dist
};

@group(0) @binding(0) var<uniform> u: TerrainUniforms;

struct TerrainVsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) splat_weights: vec4<f32>,
};

struct TerrainVsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) splat_weights: vec4<f32>,
};

struct TerrainFsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
};

struct TerrainTemporalOut {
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

@vertex
fn vs_terrain(in: TerrainVsIn) -> TerrainVsOut {
    var out: TerrainVsOut;
    out.clip = u.view_proj * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.normal = normalize(in.normal);
    out.uv = in.uv;
    out.splat_weights = in.splat_weights;
    return out;
}

fn shade_terrain(in: TerrainVsOut) -> TerrainTemporalOut {
    let n = normalize(in.normal);
    let h_scale = max(u.light_color_height.w, 1.0);
    let norm_h = clamp(in.world_pos.y / h_scale, 0.0, 1.2);
    let slope = clamp(1.0 - n.y, 0.0, 1.0);

    // Subtle procedural micro-detail so large terrain reads crisp at close range
    let detail = value_noise(in.world_pos.xz * 0.45) * 0.18 + value_noise(in.world_pos.xz * 2.1) * 0.08 - 0.13;

    // 4-layer auto-splat PBR: Sand (low valley) / Grass (mid) / Rock (steep slope) / Snow (high altitude)
    let sand_col = vec3<f32>(0.64, 0.56, 0.40) * (1.0 + detail * 0.5);
    let grass_col = vec3<f32>(0.16, 0.34, 0.11) * (1.0 + detail * 0.7);
    let rock_col = vec3<f32>(0.30, 0.29, 0.28) * (1.0 + detail);
    let snow_col = vec3<f32>(0.90, 0.94, 0.98) * (1.0 + detail * 0.2);

    let splat_pos = max(in.splat_weights, vec4<f32>(0.0));
    let splat_sum = dot(splat_pos, vec4<f32>(1.0));

    var albedo: vec3<f32>;
    var roughness: f32;
    if splat_sum >= 0.001 {
        let sw = splat_pos / splat_sum;
        albedo = sand_col * sw.x + grass_col * sw.y + rock_col * sw.z + snow_col * sw.w;
        roughness = 0.72 * sw.x + 0.84 * sw.y + 0.90 * sw.z + 0.42 * sw.w;
    } else {
        let w_sand = 1.0 - smoothstep(0.06, 0.22, norm_h + detail * 0.12);
        let w_snow = smoothstep(0.62, 0.84, norm_h + detail * 0.15) * (1.0 - smoothstep(0.28, 0.55, slope));
        let w_rock = smoothstep(0.22, 0.48, slope + detail * 0.08);

        albedo = mix(grass_col, sand_col, w_sand);
        albedo = mix(albedo, rock_col, w_rock);
        albedo = mix(albedo, snow_col, w_snow);

        roughness = mix(0.84, 0.72, w_sand);
        roughness = mix(roughness, 0.90, w_rock);
        roughness = mix(roughness, 0.42, w_snow);
    }

    let l = normalize(u.light_dir_intensity.xyz);
    let v = normalize(u.camera_pos_time.xyz - in.world_pos);
    let h_vec = normalize(v + l);
    let ndl = max(dot(n, l), 0.0);
    let ndh = max(dot(n, h_vec), 0.0);

    let sun_rad = u.light_color_height.rgb * max(u.light_dir_intensity.w, 0.2);
    let diff = albedo * (ndl / 3.14159265) * sun_rad;
    let spec_pow = mix(48.0, 6.0, roughness);
    let spec = vec3<f32>(0.04) * pow(ndh, spec_pow) * sun_rad * ndl;
    let sky_hemi = mix(vec3<f32>(0.07, 0.06, 0.05), vec3<f32>(0.22, 0.30, 0.42), n.y * 0.5 + 0.5);
    let hdr = diff + spec + albedo * sky_hemi;

    var out: TerrainTemporalOut;
    out.color = vec4<f32>(aces_tonemap(hdr), 1.0);
    out.aux = vec4<f32>(n * 0.5 + 0.5, roughness);
    out.hdr = vec4<f32>(hdr, 1.0);
    out.motion = vec2<f32>(0.0);
    return out;
}

@fragment
fn fs_terrain(in: TerrainVsOut) -> TerrainFsOut {
    let s = shade_terrain(in);
    return TerrainFsOut(s.color, s.aux);
}

@fragment
fn fs_terrain_temporal(in: TerrainVsOut) -> TerrainTemporalOut {
    return shade_terrain(in);
}

// ---- GPU-Instanced Wind Foliage (Grass Blades + Shrubs + Pine Trees) ----

struct FoliageInstIn {
    @location(0) inst_pos: vec3<f32>,
    @location(1) inst_scale: f32,
    @location(2) inst_yaw: f32,
    @location(3) inst_kind: u32,
    @location(4) inst_wind_phase: f32,
};

struct FoliageVsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) height_t: f32,
    @location(4) fade: f32,
};

@vertex
fn vs_foliage(@builtin(vertex_index) vi: u32, inst: FoliageInstIn) -> FoliageVsOut {
    // Two crossed quads (12 vertices = 4 triangles) per instance for volumetric coverage from any angle.
    let quad_idx = vi / 6u;
    let corner = vi % 6u;
    var local_xy = vec2<f32>(0.0);
    switch corner {
        case 0u: { local_xy = vec2<f32>(-0.5, 0.0); }
        case 1u: { local_xy = vec2<f32>( 0.5, 0.0); }
        case 2u: { local_xy = vec2<f32>( 0.0, 1.0); }
        case 3u: { local_xy = vec2<f32>(-0.35, 0.0); }
        case 4u: { local_xy = vec2<f32>( 0.35, 0.0); }
        default: { local_xy = vec2<f32>( 0.0, 1.0); }
    }

    let is_tree = inst.inst_kind >= 2u;
    let is_shrub = inst.inst_kind == 1u;
    let width_mul = select(select(0.22, 0.65, is_shrub), 1.35, is_tree);
    let height_mul = select(select(0.75, 1.10, is_shrub), 3.60, is_tree);

    let angle = inst.inst_yaw + f32(quad_idx) * 1.5707963;
    let ca = cos(angle);
    let sa = sin(angle);

    let lx = local_xy.x * width_mul * inst.inst_scale;
    let ly = local_xy.y * height_mul * inst.inst_scale;

    // Dual-frequency sinusoidal wind sway weighted quadratically by blade height
    let t = u.camera_pos_time.w;
    let wind_dir = u.wind_params.xy;
    let wind_str = u.wind_params.z;
    let phase = inst.inst_wind_phase + dot(inst.inst_pos.xz, vec2<f32>(0.23, 0.19));
    let sway = (sin(t * 2.4 + phase) * 0.65 + sin(t * 5.1 + phase * 1.7) * 0.35) * wind_str;
    let bend = sway * local_xy.y * local_xy.y * select(0.45, 0.18, is_tree) * inst.inst_scale;

    let world = inst.inst_pos + vec3<f32>(
        lx * ca + wind_dir.x * bend,
        ly,
        lx * sa + wind_dir.y * bend,
    );

    let dist = length(world - u.camera_pos_time.xyz);
    let fade_dist = max(u.wind_params.w, 10.0);
    let fade = 1.0 - smoothstep(fade_dist * 0.72, fade_dist, dist);

    let base_col = select(
        select(vec3<f32>(0.11, 0.28, 0.07), vec3<f32>(0.14, 0.30, 0.10), is_shrub),
        vec3<f32>(0.08, 0.20, 0.09),
        is_tree,
    );
    let tip_col = select(
        select(vec3<f32>(0.34, 0.56, 0.14), vec3<f32>(0.28, 0.46, 0.15), is_shrub),
        vec3<f32>(0.16, 0.34, 0.14),
        is_tree,
    );

    var out: FoliageVsOut;
    out.clip = u.view_proj * vec4<f32>(world, 1.0);
    out.world_pos = world;
    out.normal = normalize(vec3<f32>(-sa * 0.35, 0.90, ca * 0.35));
    out.color = mix(base_col, tip_col, local_xy.y);
    out.height_t = local_xy.y;
    out.fade = fade;
    return out;
}

fn shade_foliage(in: FoliageVsOut) -> TerrainTemporalOut {
    if in.fade < 0.04 {
        discard;
    }
    let n = normalize(in.normal);
    let l = normalize(u.light_dir_intensity.xyz);
    let v = normalize(u.camera_pos_time.xyz - in.world_pos);
    // Foliage wrap diffuse + backlit translucency
    let ndl = clamp((dot(n, l) + 0.45) / 1.45, 0.0, 1.0);
    let backlit = pow(clamp(dot(v, -l), 0.0, 1.0), 3.0) * 0.35 * in.height_t;
    let sun_rad = u.light_color_height.rgb * max(u.light_dir_intensity.w, 0.2);
    let sky_amb = vec3<f32>(0.14, 0.20, 0.26);
    let hdr = in.color * ((ndl + backlit) * sun_rad * 0.45 + sky_amb);

    var out: TerrainTemporalOut;
    out.color = vec4<f32>(aces_tonemap(hdr), 1.0);
    out.aux = vec4<f32>(n * 0.5 + 0.5, 0.72);
    out.hdr = vec4<f32>(hdr, 1.0);
    out.motion = vec2<f32>(0.0);
    return out;
}

@fragment
fn fs_foliage(in: FoliageVsOut) -> TerrainFsOut {
    let s = shade_foliage(in);
    return TerrainFsOut(s.color, s.aux);
}

@fragment
fn fs_foliage_temporal(in: FoliageVsOut) -> TerrainTemporalOut {
    return shade_foliage(in);
}
