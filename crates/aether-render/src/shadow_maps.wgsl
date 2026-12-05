// Depth-only shadow caster shaders: vertex stage only, no colour targets.
// Used for cascade layers, spot/point atlas tiles and the camera-space contact-shadow depth.

struct PassUniforms {
    view_proj: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> pass_u: PassUniforms;

struct CasterIn {
    @location(0) position: vec3<f32>,
    @location(2) i_model0: vec4<f32>,
    @location(3) i_model1: vec4<f32>,
    @location(4) i_model2: vec4<f32>,
    @location(5) i_model3: vec4<f32>,
};

@vertex
fn vs_caster(in: CasterIn) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(in.i_model0, in.i_model1, in.i_model2, in.i_model3);
    return pass_u.view_proj * model * vec4<f32>(in.position, 1.0);
}

// Full-screen triangle at the far plane: resets a tile (inside the scissor) to depth 1.
@vertex
fn vs_clear(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 1.0, 1.0);
}
