struct AetherMaterialInputs {
    uv0: vec2<f32>,
    uv1: vec2<f32>,
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    world_tangent: vec3<f32>,
    view_direction: vec3<f32>,
    vertex_color: vec4<f32>,
    time: f32,
}

struct AetherPbrOutput {
    base_color: vec3<f32>,
    metallic: f32,
    roughness: f32,
    normal_ts: vec3<f32>,
    emissive: vec3<f32>,
    ao: f32,
    opacity: f32,
    alpha_cutoff: f32,
}

struct AetherMaterialParams {
    values: array<vec4<f32>, 2>,
}
@group(1) @binding(1) var<uniform> mg_params: AetherMaterialParams;

@group(1) @binding(0) var mg_sampler: sampler;
@group(1) @binding(2) var mg_tex0: texture_2d<f32>;
@group(1) @binding(3) var mg_tex1: texture_2d<f32>;

fn mg_unit3(v: vec3<f32>) -> vec3<f32> {
    let scale = max(max(abs(v.x), abs(v.y)), abs(v.z));
    if scale > 0.0 {
        return normalize(v / scale);
    }
    return vec3<f32>(0.0);
}

fn mg_fresnel(normal: vec3<f32>, view: vec3<f32>, f0: f32, power: f32) -> f32 {
    let cosine = clamp(dot(mg_unit3(normal), mg_unit3(view)), 0.0, 1.0);
    let base = clamp(f0, 0.0, 1.0);
    return base + (1.0 - base) * pow(1.0 - cosine, max(power, 0.0001));
}

fn aether_eval_material(surface: AetherMaterialInputs) -> AetherPbrOutput {
    let v0: vec2<f32> = surface.uv0;
    let v1: vec2<f32> = mg_params.values[0].xy;
    let v2: f32 = surface.time;
    let v3: vec2<f32> = v0 + v1 * v2;
    let v4: vec4<f32> = textureSample(mg_tex0, mg_sampler, v3);
    let v5: vec3<f32> = v4.xyz;
    let v6: vec3<f32> = mg_params.values[1].xyz;
    let v7: vec3<f32> = v5 * v6;
    let v8: f32 = 1.0f;
    let v9: vec3<f32> = surface.world_normal;
    let v10: vec3<f32> = surface.view_direction;
    let v11: f32 = 0.04f;
    let v12: f32 = 5.0f;
    let v13: f32 = mg_fresnel(v9, v10, v11, v12);
    let v14: vec3<f32> = mix(v7, vec3<f32>(v8), vec3<f32>(v13));
    let v15: f32 = 0.25f;
    let v16: vec4<f32> = textureSample(mg_tex1, mg_sampler, v0);
    let v17: f32 = v16.w;
    return AetherPbrOutput(
        v14, // base_color
        clamp(0.0f, 0.0, 1.0), // metallic
        clamp(v15, 0.04, 1.0), // roughness
        vec3<f32>(0.0f, 0.0f, 1.0f), // normal_ts
        max(vec3<f32>(0.0f, 0.0f, 0.0f), vec3<f32>(0.0)), // emissive
        clamp(1.0f, 0.0, 1.0), // ao
        clamp(v17, 0.0, 1.0), // opacity
        clamp(0.0f, 0.0, 1.0), // alpha_cutoff
    );
}
