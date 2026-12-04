// Aether Weighted Blended Order-Independent Transparency (McGuire-Bavoil 2013)
// + Snell Chromatic Glass Refraction.

struct OitFrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos_aspect: vec4<f32>, // xyz = eye, w = aspect
    light_dir_intensity: vec4<f32>,
    viewport_inv: vec4<f32>,      // xy = 1/w, 1/h, zw = w, h
};

struct OitDrawUniforms {
    color: vec4<f32>,             // rgb = tint/albedo, a = opacity
    glass_params: vec4<f32>,      // x = ior, y = roughness, z = dispersion, w = unused
};

@group(0) @binding(0) var<uniform> frame: OitFrameUniforms;
@group(0) @binding(1) var opaque_color: texture_2d<f32>;
@group(0) @binding(2) var opaque_sampler: sampler;
@group(1) @binding(0) var<uniform> draw_u: OitDrawUniforms;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) view_depth: f32,
};

@vertex
fn vs_oit(in: VsIn) -> VsOut {
    var out: VsOut;
    let clip = frame.view_proj * vec4<f32>(in.position, 1.0);
    out.clip = clip;
    out.world_pos = in.position;
    out.world_normal = normalize(in.normal);
    out.view_depth = max(clip.w, 0.05);
    return out;
}

struct OitAccumOut {
    @location(0) accum: vec4<f32>,
    @location(1) reveal: f32,
};

fn schlick_fresnel(cos_theta: f32, ior: f32) -> f32 {
    let r0_s = (ior - 1.0) / max(ior + 1.0, 1.0e-4);
    let r0 = r0_s * r0_s;
    let om = clamp(1.0 - cos_theta, 0.0, 1.0);
    let om2 = om * om;
    return r0 + (1.0 - r0) * (om2 * om2 * om);
}

@fragment
fn fs_oit_accum(in: VsOut, @builtin(front_facing) front_facing: bool) -> OitAccumOut {
    let n_raw = normalize(in.world_normal);
    let n = select(-n_raw, n_raw, front_facing);
    let v = normalize(frame.camera_pos_aspect.xyz - in.world_pos);
    let l = normalize(frame.light_dir_intensity.xyz);
    let h = normalize(v + l);

    let ndv = max(dot(n, v), 0.001);
    let ndl = max(dot(n, l), 0.0);
    let ndh = max(dot(n, h), 0.0);

    let tint = draw_u.color.rgb;
    let base_alpha = clamp(draw_u.color.a, 0.01, 0.99);
    let ior = max(draw_u.glass_params.x, 1.0);
    let roughness = clamp(draw_u.glass_params.y, 0.02, 1.0);
    let dispersion = clamp(draw_u.glass_params.z, 0.0, 0.25);

    // Screen-space Snell chromatic refraction when IOR > 1.001
    let screen_uv = in.clip.xy * frame.viewport_inv.xy;
    var final_rgb = tint * (0.28 + 0.72 * ndl);

    if ior > 1.001 {
        let eta_g = 1.0 / ior;
        let eta_r = 1.0 / max(ior - dispersion * 0.5, 1.001);
        let eta_b = 1.0 / (ior + dispersion * 0.5);

        let refr_r = refract(-v, n, eta_r);
        let refr_g = refract(-v, n, eta_g);
        let refr_b = refract(-v, n, eta_b);

        // Project refracted offset into screen UV space
        let strength = clamp((ior - 1.0) * 0.085, 0.0, 0.15) * (1.0 - roughness * 0.65);
        let off_r = (refr_r.xy - (-v).xy) * strength;
        let off_g = (refr_g.xy - (-v).xy) * strength;
        let off_b = (refr_b.xy - (-v).xy) * strength;

        let uv_r = clamp(screen_uv + vec2<f32>(off_r.x, -off_r.y), vec2<f32>(0.001), vec2<f32>(0.999));
        let uv_g = clamp(screen_uv + vec2<f32>(off_g.x, -off_g.y), vec2<f32>(0.001), vec2<f32>(0.999));
        let uv_b = clamp(screen_uv + vec2<f32>(off_b.x, -off_b.y), vec2<f32>(0.001), vec2<f32>(0.999));

        let bg_r = textureSampleLevel(opaque_color, opaque_sampler, uv_r, 0.0).r;
        let bg_g = textureSampleLevel(opaque_color, opaque_sampler, uv_g, 0.0).g;
        let bg_b = textureSampleLevel(opaque_color, opaque_sampler, uv_b, 0.0).b;
        let refracted = vec3<f32>(bg_r, bg_g, bg_b);

        // Dual-lobe Fresnel specular highlight + Beer-Lambert optical glass absorption
        let fresnel = schlick_fresnel(ndv, ior);
        let spec_exp = mix(220.0, 14.0, roughness);
        let spec_tight = pow(ndh, spec_exp) * (1.6 - roughness);
        let spec_broad = pow(ndh, max(spec_exp * 0.18, 4.0)) * 0.28;
        let spec = (spec_tight + spec_broad) * frame.light_dir_intensity.w;
        let refl_dir = reflect(-v, n);
        let env_refl = mix(vec3<f32>(0.08, 0.10, 0.14), vec3<f32>(0.48, 0.64, 0.88), refl_dir.y * 0.5 + 0.5);

        let optical_path = 1.0 / max(ndv, 0.25);
        let absorb = exp(-(vec3<f32>(1.0) - clamp(tint, vec3<f32>(0.05), vec3<f32>(1.0))) * (base_alpha * optical_path * 1.45));
        let transmitted = refracted * absorb;
        final_rgb = mix(transmitted, env_refl, clamp(fresnel * 0.88, 0.0, 0.94)) + vec3<f32>(spec);
    } else {
        // Non-refractive translucent layer (stained glass / smoke / holographic tint)
        let spec_exp = mix(96.0, 8.0, roughness);
        let spec = pow(ndh, spec_exp) * 0.35 * frame.light_dir_intensity.w;
        final_rgb = final_rgb + vec3<f32>(spec);
    }

    // McGuire-Bavoil (2013) depth-weighted OIT weight function
    let z = in.view_depth;
    let z5 = z / 5.0;
    let z200 = z / 200.0;
    let z200_3 = z200 * z200 * z200;
    let weight = clamp(
        base_alpha * max(1.0e-2, min(3.0e3, 10.0 / (1.0e-5 + z5 * z5 + z200_3 * z200_3))),
        1.0e-2,
        3.0e3,
    );

    var out: OitAccumOut;
    out.accum = vec4<f32>(final_rgb * base_alpha, base_alpha) * weight;
    out.reveal = base_alpha;
    return out;
}

// ---- Fullscreen OIT Composite Pass ----

@group(0) @binding(0) var accum_tex: texture_2d<f32>;
@group(0) @binding(1) var reveal_tex: texture_2d<f32>;

struct CompVsOut {
    @builtin(position) clip: vec4<f32>,
};

@vertex
fn vs_oit_composite(@builtin(vertex_index) vi: u32) -> CompVsOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    var out: CompVsOut;
    out.clip = vec4<f32>(pos[vi], 0.0, 1.0);
    return out;
}

@fragment
fn fs_oit_composite(in: CompVsOut) -> @location(0) vec4<f32> {
    let coord = vec2<i32>(in.clip.xy);
    let reveal = textureLoad(reveal_tex, coord, 0).r;
    if reveal >= 0.9999 {
        discard;
    }
    let accum = textureLoad(accum_tex, coord, 0);
    let avg_rgb = accum.rgb / max(accum.a, 1.0e-5);
    let alpha = clamp(1.0 - reveal, 0.0, 1.0);
    return vec4<f32>(avg_rgb, alpha);
}
