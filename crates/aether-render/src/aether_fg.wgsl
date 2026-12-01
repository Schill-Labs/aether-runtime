struct FrameGenUniforms {
    depth_range: vec2f,
    phase_t: f32,
    history_valid: u32,
};

@group(0) @binding(0) var prev_color: texture_2d<f32>;
@group(0) @binding(1) var prev_depth: texture_2d<f32>;
@group(0) @binding(2) var curr_color: texture_2d<f32>;
@group(0) @binding(3) var curr_depth: texture_depth_2d;
@group(0) @binding(4) var curr_motion: texture_2d<f32>;
@group(0) @binding(5) var linear_samp: sampler;
@group(0) @binding(6) var<uniform> params: FrameGenUniforms;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let points = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return vec4f(points[index], 0.0, 1.0);
}

fn to_eye_depth(raw_depth: f32) -> f32 {
    if raw_depth >= 0.9999 {
        return 1.0e5;
    }
    let n = params.depth_range.x;
    let f = params.depth_range.y;
    return n * f / max(f - raw_depth * (f - n), 1.0e-5);
}

fn load_motion(px: vec2f, extent: vec2f) -> vec2f {
    let ipx = clamp(vec2i(px), vec2i(0), vec2i(extent) - vec2i(1));
    return textureLoad(curr_motion, ipx, 0).xy;
}

fn sample_prev_color(px: vec2f, extent: vec2f) -> vec4f {
    let uv = clamp(px / extent, vec2f(0.0), vec2f(1.0));
    return textureSampleLevel(prev_color, linear_samp, uv, 0.0);
}

fn sample_curr_color(px: vec2f, extent: vec2f) -> vec4f {
    let uv = clamp(px / extent, vec2f(0.0), vec2f(1.0));
    return textureSampleLevel(curr_color, linear_samp, uv, 0.0);
}

fn sample_prev_depth(px: vec2f, extent: vec2f) -> f32 {
    let ipx = clamp(vec2i(px), vec2i(0), vec2i(extent) - vec2i(1));
    return textureLoad(prev_depth, ipx, 0).r;
}

fn sample_curr_depth(px: vec2f, extent: vec2f) -> f32 {
    let ipx = clamp(vec2i(px), vec2i(0), vec2i(extent) - vec2i(1));
    return to_eye_depth(textureLoad(curr_depth, ipx, 0));
}

struct Match {
    score: f32,
    color: vec3f,
};

fn evaluate_candidate(q: vec2f, v: vec2f, extent: vec2f, t: f32) -> Match {
    let p_prev = q + t * v;
    let p_curr = q - (1.0 - t) * v;
    if any(p_prev < vec2f(0.0)) || any(p_prev >= extent) || any(p_curr < vec2f(0.0)) || any(p_curr >= extent) {
        return Match(1.0e9, sample_curr_color(q, extent).rgb);
    }
    let d_prev = sample_prev_depth(p_prev, extent);
    let d_curr = sample_curr_depth(p_curr, extent);
    let c_prev = sample_prev_color(p_prev, extent).rgb;
    let c_curr = sample_curr_color(p_curr, extent).rgb;

    // Self-consistency check: at p_curr in frame 1, does motion(p_curr) agree with v?
    let v_at_curr = load_motion(p_curr, extent);
    let mv_err = length(v_at_curr - v);

    let min_d = max(min(d_prev, d_curr), 0.1);
    let depth_rel = abs(d_prev - d_curr) / min_d;
    let color_diff = length(c_prev - c_curr);

    // Low score = strong bidirectional match. Slight preference for closer (foreground) objects on tie.
    let score = depth_rel * 8.0 + color_diff * 2.0 + mv_err * 0.12 + min_d * 0.0005;

    var out_color = mix(c_prev, c_curr, t);
    if depth_rel > 0.06 {
        // Disocclusion / occlusion boundary: pick the background (farther) surface cleanly.
        out_color = select(c_curr, c_prev, d_prev > d_curr);
    }
    return Match(score, out_color);
}

@fragment
fn fs_main(@builtin(position) screen: vec4f) -> @location(0) vec4f {
    let q = screen.xy;
    let extent = vec2f(textureDimensions(curr_color));
    let t = clamp(params.phase_t, 0.0, 1.0);
    if params.history_valid == 0u {
        return vec4f(sample_curr_color(q, extent).rgb, 1.0);
    }

    // Iterative bidirectional flow refinement + multi-scale spatial search for fast foreground movers.
    let v0 = load_motion(q, extent);
    let v1 = load_motion(q - (1.0 - t) * v0, extent);
    let v2 = load_motion(q - (1.0 - t) * v1, extent);

    var best = evaluate_candidate(q, v0, extent, t);
    for (var i = 0; i < 2; i += 1) {
        let vc = select(v1, v2, i == 1);
        let m = evaluate_candidate(q, vc, extent, t);
        if m.score < best.score {
            best = m;
        }
    }

    let offsets = array<vec2f, 8>(
        vec2f(1.0, 0.0), vec2f(-1.0, 0.0), vec2f(0.0, 1.0), vec2f(0.0, -1.0),
        vec2f(0.707, 0.707), vec2f(-0.707, 0.707), vec2f(0.707, -0.707), vec2f(-0.707, -0.707),
    );
    let radii = array<f32, 3>(8.0, 20.0, 42.0);
    for (var r = 0; r < 3; r += 1) {
        let rad = radii[r];
        for (var k = 0; k < 8; k += 1) {
            let tap_v = load_motion(q + offsets[k] * rad, extent);
            let m = evaluate_candidate(q, tap_v, extent, t);
            if m.score < best.score {
                best = m;
            }
            // One flow-step back from the neighbor velocity catches foreground moving across q.
            let shifted_v = load_motion(q - (1.0 - t) * tap_v, extent);
            let m2 = evaluate_candidate(q, shifted_v, extent, t);
            if m2.score < best.score {
                best = m2;
            }
        }
    }

    return vec4f(best.color, 1.0);
}
