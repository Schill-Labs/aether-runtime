struct Resolve {
    depth_range: vec2f,
    jitter_delta: vec2f,
    render_extent: vec2f,
    output_extent: vec2f,
    history_valid: u32,
    tone_map_exposure: f32,
    denoise_strength: f32,
    _padding: u32,
};

@group(0) @binding(0) var current_color: texture_2d<f32>;
@group(0) @binding(1) var current_depth: texture_depth_2d;
@group(0) @binding(2) var motion: texture_2d<f32>;
@group(0) @binding(3) var previous_color: texture_2d<f32>;
@group(0) @binding(4) var previous_depth: texture_2d<f32>;
@group(0) @binding(5) var<uniform> settings: Resolve;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let points = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return vec4f(points[index], 0.0, 1.0);
}

struct Resolved {
    @location(0) history: vec4f,
    @location(1) depth: f32,
    @location(2) mapped: vec4f,
};

fn linear_eye_depth(d: f32) -> f32 {
    let near = settings.depth_range.x;
    let far = settings.depth_range.y;
    return near * far / max(far - d * (far - near), 1.0e-5);
}

fn luma(c: vec3f) -> f32 {
    return dot(max(c, vec3f(0.0)), vec3f(0.2126, 0.7152, 0.0722));
}

@fragment
fn fs_main(@builtin(position) screen: vec4f) -> Resolved {
    let out_pixel = vec2i(screen.xy);
    let render_extent_i = vec2i(textureDimensions(current_color));
    let output_extent_i = vec2i(textureDimensions(previous_color));
    let scale_to_render = settings.render_extent / max(settings.output_extent, vec2f(1.0));
    let scale_to_output = settings.output_extent / max(settings.render_extent, vec2f(1.0));
    let upscaling = any(render_extent_i != output_extent_i);

    let r_pos = select(screen.xy, screen.xy * scale_to_render, upscaling);
    let r_pixel = clamp(vec2i(r_pos), vec2i(0), render_extent_i - vec2i(1));

    let center_sample = textureLoad(current_color, r_pixel, 0);
    let center_depth = textureLoad(current_depth, r_pixel, 0);

    // Closest-depth pixel in 3x3 render neighborhood for crisp silhouette velocity dilation during upscaling.
    var vel_pixel = r_pixel;
    var best_depth = center_depth;
    if upscaling {
        for (var dy = -1; dy <= 1; dy += 1) {
            for (var dx = -1; dx <= 1; dx += 1) {
                let tap = clamp(r_pixel + vec2i(dx, dy), vec2i(0), render_extent_i - vec2i(1));
                let td = textureLoad(current_depth, tap, 0);
                if td < best_depth {
                    best_depth = td;
                    vel_pixel = tap;
                }
            }
        }
    }

    if center_depth >= 1.0 && best_depth >= 1.0 {
        // The authored background is already in display-linear space.
        return Resolved(vec4f(center_sample.rgb, 1.0), 0.0, vec4f(center_sample.rgb, 1.0));
    }

    let eye_depth = linear_eye_depth(select(center_depth, best_depth, upscaling && center_depth >= 1.0));

    // Reconstruct current color (depth-aware bilinear when upscaling, exact load at native scale).
    var current_rgb = center_sample.rgb;
    var expected = select(center_sample.a, textureLoad(current_color, vel_pixel, 0).a, upscaling);
    if upscaling {
        let coord = r_pos - 0.5;
        let origin = vec2i(floor(coord));
        let sub = fract(coord);
        var accum = vec3f(0.0);
        var w_sum = 0.0;
        let depth_tol = max(0.06, 0.04 * eye_depth);
        for (var y = 0; y <= 1; y += 1) {
            for (var x = 0; x <= 1; x += 1) {
                let tap = clamp(origin + vec2i(x, y), vec2i(0), render_extent_i - vec2i(1));
                let td = textureLoad(current_depth, tap, 0);
                if td < 1.0 {
                    let te = linear_eye_depth(td);
                    let dw = exp(-abs(te - eye_depth) / depth_tol);
                    let b = vec2f(1.0) - abs(sub - vec2f(f32(x), f32(y)));
                    let w = max(b.x * b.y, 1.0e-4) * dw;
                    accum += textureLoad(current_color, tap, 0).rgb * w;
                    w_sum += w;
                }
            }
        }
        if w_sum > 1.0e-4 {
            current_rgb = accum / w_sum;
        }
    }

    // Optional edge-preserving 3x3 bilateral spatial denoiser for low-spp RT GI/reflections.
    if settings.denoise_strength > 0.001 && center_depth < 1.0 {
        let c_luma = luma(current_rgb);
        let depth_sigma = max(0.04 * eye_depth, 0.02);
        let luma_sigma = max(0.16 * c_luma + 0.025, 0.025);
        var d_sum = current_rgb;
        var d_weight = 1.0;
        for (var dy = -1; dy <= 1; dy += 1) {
            for (var dx = -1; dx <= 1; dx += 1) {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let tap = clamp(r_pixel + vec2i(dx, dy), vec2i(0), render_extent_i - vec2i(1));
                let td = textureLoad(current_depth, tap, 0);
                if td >= 1.0 {
                    continue;
                }
                let te = linear_eye_depth(td);
                let tc = textureLoad(current_color, tap, 0).rgb;
                let w_depth = exp(-abs(te - eye_depth) / depth_sigma);
                let w_luma = exp(-abs(luma(tc) - c_luma) / luma_sigma);
                let w_spatial = select(0.5, 0.75, dx == 0 || dy == 0);
                let w = w_depth * w_luma * w_spatial * settings.denoise_strength;
                d_sum += tc * w;
                d_weight += w;
            }
        }
        current_rgb = d_sum / d_weight;
    }

    var result = current_rgb;
    if settings.history_valid != 0u && expected > 0.0 {
        // Motion is unjittered previous minus current in render-pixel coordinates.
        let mv_render = textureLoad(motion, vel_pixel, 0).xy + settings.jitter_delta;
        let mv_out = select(mv_render, mv_render * scale_to_output, upscaling);
        let coord = screen.xy + mv_out - 0.5;
        if all(coord >= vec2f(-0.5)) && all(coord < vec2f(output_extent_i) - 0.5) {
            let origin = vec2i(floor(coord));
            let subpixel = fract(coord);
            let tolerance = max(0.02, 0.015 * expected);
            var sum = vec3f(0.0);
            var weight = 0.0;
            for (var y = 0; y <= 1; y += 1) {
                for (var x = 0; x <= 1; x += 1) {
                    let tap = origin + vec2i(x, y);
                    if all(tap >= vec2i(0)) && all(tap < output_extent_i) {
                        let old_depth = textureLoad(previous_depth, tap, 0).r;
                        if old_depth > 0.0 && abs(old_depth - expected) <= tolerance {
                            let blend = vec2f(1.0) - abs(subpixel - vec2f(f32(x), f32(y)));
                            let w = blend.x * blend.y;
                            sum += w * textureLoad(previous_color, tap, 0).rgb;
                            weight += w;
                        }
                    }
                }
            }
            if weight > 0.0 {
                // Salvi (2016) variance-clipped progressive temporal accumulation:
                // tight 1.25-sigma clamp on moving pixels (zero ghosting), wide 3.5-sigma + 0.955 blend
                // on settled pixels for unbiased multi-frame RT convergence.
                var m1 = vec3f(0.0);
                var m2 = vec3f(0.0);
                for (var y = -1; y <= 1; y += 1) {
                    for (var x = -1; x <= 1; x += 1) {
                        let tap = clamp(r_pixel + vec2i(x, y), vec2i(0), render_extent_i - vec2i(1));
                        let color = textureLoad(current_color, tap, 0).rgb;
                        m1 += color;
                        m2 += color * color;
                    }
                }
                m1 /= 9.0;
                let sigma = sqrt(max(m2 / 9.0 - m1 * m1, vec3f(0.0)));
                let motion_t = clamp(length(mv_out) * 2.5, 0.0, 1.0);
                let gamma = mix(3.5, 1.25, motion_t);
                let low = max(m1 - gamma * sigma, vec3f(0.0));
                let high = m1 + gamma * sigma;
                let history = clamp(sum / weight, low, high);
                let blend_cap = select(mix(0.975, 0.875, motion_t), 0.915, upscaling);
                result = mix(current_rgb, history, blend_cap * weight);
            }
        }
    }

    let c = max(result, vec3f(0.0)) * abs(settings.tone_map_exposure);
    var mapped: vec3f;
    if settings.tone_map_exposure < 0.0 {
        mapped = clamp((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14), vec3f(0.0), vec3f(1.0));
    } else {
        mapped = c / (c + vec3f(1.0));
    }
    return Resolved(vec4f(result, 1.0), eye_depth, vec4f(mapped, 1.0));
}
