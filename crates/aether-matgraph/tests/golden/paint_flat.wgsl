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
    values: array<vec4<f32>, 1>,
}
@group(1) @binding(1) var<uniform> mg_params: AetherMaterialParams;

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
    let v0: vec3<f32> = vec3<f32>(0.2f, 0.25f, 0.4f);
    let v1: vec3<f32> = mg_params.values[0].xyz;
    let v2: vec3<f32> = v0 * v1;
    let v3: f32 = 1.0f;
    let v4: vec3<f32> = surface.world_normal;
    let v5: vec3<f32> = surface.view_direction;
    let v6: f32 = 0.04f;
    let v7: f32 = 5.0f;
    let v8: f32 = mg_fresnel(v4, v5, v6, v7);
    let v9: vec3<f32> = mix(v2, vec3<f32>(v3), vec3<f32>(v8));
    let v10: f32 = 0.25f;
    let v11: f32 = 1.0f;
    return AetherPbrOutput(
        v9, // base_color
        clamp(0.0f, 0.0, 1.0), // metallic
        clamp(v10, 0.04, 1.0), // roughness
        vec3<f32>(0.0f, 0.0f, 1.0f), // normal_ts
        max(vec3<f32>(0.0f, 0.0f, 0.0f), vec3<f32>(0.0)), // emissive
        clamp(1.0f, 0.0, 1.0), // ao
        clamp(v11, 0.0, 1.0), // opacity
        clamp(0.0f, 0.0, 1.0), // alpha_cutoff
    );
}
