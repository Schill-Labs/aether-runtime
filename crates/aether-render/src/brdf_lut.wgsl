@group(0) @binding(0) var brdf_out: texture_storage_2d<rgba16float, write>;

const PI: f32 = 3.14159265359;
const SAMPLES: u32 = 512u;

fn g_schlick_ggx_ibl(n_dot_v: f32, roughness: f32) -> f32 {
    let a = roughness;
    let k = (a * a) * 0.5;
    return n_dot_v / max(n_dot_v * (1.0 - k) + k, 1.0e-5);
}

fn g_smith_ibl(n_dot_v: f32, n_dot_l: f32, roughness: f32) -> f32 {
    return g_schlick_ggx_ibl(n_dot_v, roughness) * g_schlick_ggx_ibl(n_dot_l, roughness);
}

@compute @workgroup_size(8, 8)
fn integrate_brdf(@builtin(global_invocation_id) id: vec3u) {
    let dims = textureDimensions(brdf_out);
    if id.x >= dims.x || id.y >= dims.y {
        return;
    }
    let n_dot_v = clamp((f32(id.x) + 0.5) / f32(dims.x), 1.0e-4, 1.0);
    let roughness = clamp((f32(id.y) + 0.5) / f32(dims.y), 0.01, 1.0);
    let a = roughness * roughness;
    let a2 = a * a;

    let v = vec3f(sqrt(max(1.0 - n_dot_v * n_dot_v, 0.0)), 0.0, n_dot_v);
    var scale = 0.0;
    var bias = 0.0;

    for (var i = 0u; i < SAMPLES; i += 1u) {
        let u1 = (f32(i) + 0.5) / f32(SAMPLES);
        let u2 = (f32(reverseBits(i)) + 0.5) * 2.3283064365386963e-10;
        let phi = 2.0 * PI * u1;
        let cos_t = sqrt((1.0 - u2) / max(1.0 + (a2 - 1.0) * u2, 1.0e-5));
        let sin_t = sqrt(max(1.0 - cos_t * cos_t, 0.0));
        let h = vec3f(cos(phi) * sin_t, sin(phi) * sin_t, cos_t);
        let l = normalize(2.0 * dot(v, h) * h - v);

        let n_dot_l = max(l.z, 0.0);
        let n_dot_h = max(h.z, 0.0);
        let v_dot_h = max(dot(v, h), 0.0);

        if n_dot_l > 0.0 {
            let g = g_smith_ibl(n_dot_v, n_dot_l, roughness);
            let g_vis = (g * v_dot_h) / max(n_dot_h * n_dot_v, 1.0e-5);
            let fc = pow(clamp(1.0 - v_dot_h, 0.0, 1.0), 5.0);
            scale += (1.0 - fc) * g_vis;
            bias += fc * g_vis;
        }
    }

    let inv_n = 1.0 / f32(SAMPLES);
    textureStore(brdf_out, vec2i(id.xy), vec4f(scale * inv_n, bias * inv_n, 0.0, 1.0));
}
