struct Resolve {
    depth_range: vec2f,
    jitter_delta: vec2f,
    render_extent: vec2f,
    output_extent: vec2f,
    history_valid: u32,
    tone_map_exposure: f32,
    denoise_strength: f32,
    vignette_intensity: f32,
};

@group(0) @binding(0) var current_color: texture_2d<f32>;
@group(0) @binding(1) var current_depth: texture_depth_2d;
@group(0) @binding(2) var motion: texture_2d<f32>;
@group(0) @binding(3) var previous_color: texture_2d<f32>;
@group(0) @binding(4) var previous_depth: texture_2d<f32>;
@group(0) @binding(5) var<uniform> settings: Resolve;
@group(0) @binding(6) var current_aux: texture_2d<f32>;
@group(0) @binding(7) var previous_moments: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let points = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return vec4f(points[index], 0.0, 1.0);
}

struct Resolved {
    @location(0) history: vec4f,
    @location(1) depth: f32,
    @location(2) mapped: vec4f,
    @location(3) moments: vec4f,
};

fn linear_eye_depth(d: f32) -> f32 {
    let near = settings.depth_range.x;
    let far = settings.depth_range.y;
    return near * far / max(far - d * (far - near), 1.0e-5);
}

fn luma(c: vec3f) -> f32 {
    return dot(max(c, vec3f(0.0)), vec3f(0.2126, 0.7152, 0.0722));
}

fn rgb_to_ycocg(c: vec3f) -> vec3f {
    let co = c.r - c.b;
    let t = c.b + 0.5 * co;
    let cg = c.g - t;
    let y = t + 0.5 * cg;
    return vec3f(y, co, cg);
}

fn ycocg_to_rgb(ycc: vec3f) -> vec3f {
    let t = ycc.x - 0.5 * ycc.z;
    let g = ycc.z + t;
    let b = t - 0.5 * ycc.y;
    let r = b + ycc.y;
    return vec3f(r, g, b);
}

fn load_prev_clamped(p: vec2i, extent: vec2i) -> vec3f {
    return textureLoad(previous_color, clamp(p, vec2i(0), extent - vec2i(1)), 0).rgb;
}

fn bilerp_prev(pos: vec2f, extent: vec2i) -> vec3f {
    let o = vec2i(floor(pos));
    let f = fract(pos);
    let c00 = load_prev_clamped(o, extent);
    let c10 = load_prev_clamped(o + vec2i(1, 0), extent);
    let c01 = load_prev_clamped(o + vec2i(0, 1), extent);
    let c11 = load_prev_clamped(o + vec2i(1, 1), extent);
    return mix(mix(c00, c10, f.x), mix(c01, c11, f.x), f.y);
}

// 5-tap Jimenez / Karis Catmull-Rom sharpening history filter (preserves 1-px thin geometry & mullions).
fn sample_prev_catmull_rom(coord: vec2f, extent: vec2i) -> vec3f {
    let tc = floor(coord);
    let f = coord - tc;
    let f2 = f * f;
    let f3 = f2 * f;

    let w0 = f2 - 0.5 * (f3 + f);
    let w1 = 1.5 * f3 - 2.5 * f2 + 1.0;
    let w3 = 0.5 * (f3 - f2);
    let w2 = 1.0 - w0 - w1 - w3;

    let w12 = w1 + w2;
    let t12 = tc + w2 / max(w12, vec2f(1.0e-5));
    let t0 = tc - vec2f(1.0);
    let t3 = tc + vec2f(2.0);

    var result = vec3f(0.0);
    result += bilerp_prev(vec2f(t12.x, t0.y), extent) * (w12.x * w0.y);
    result += bilerp_prev(vec2f(t0.x, t12.y), extent) * (w0.x * w12.y);
    result += bilerp_prev(vec2f(t12.x, t12.y), extent) * (w12.x * w12.y);
    result += bilerp_prev(vec2f(t3.x, t12.y), extent) * (w3.x * w12.y);
    result += bilerp_prev(vec2f(t12.x, t3.y), extent) * (w12.x * w3.y);
    let norm = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    return max(result / max(norm, 1.0e-5), vec3f(0.0));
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
        return Resolved(vec4f(center_sample.rgb, 1.0), 0.0, vec4f(center_sample.rgb, 1.0), vec4f(0.0));
    }

    let eye_depth = linear_eye_depth(select(center_depth, best_depth, upscaling && center_depth >= 1.0));

    // Lazily compute local planar depth slope only when denoising or when base TAA depth tolerance
    // is exceeded (avoids 4 extra depth loads per 4K pixel in pure raster mode while fixing grazing floors).
    var d_l_eye = -1.0;
    var d_r_eye = -1.0;
    var d_u_eye = -1.0;
    var d_d_eye = -1.0;
    var min_dx = 0.0;
    var min_dy = 0.0;
    if settings.denoise_strength > 0.001 || upscaling {
        let d_l_raw = textureLoad(current_depth, clamp(r_pixel + vec2i(-1, 0), vec2i(0), render_extent_i - vec2i(1)), 0);
        let d_r_raw = textureLoad(current_depth, clamp(r_pixel + vec2i( 1, 0), vec2i(0), render_extent_i - vec2i(1)), 0);
        let d_u_raw = textureLoad(current_depth, clamp(r_pixel + vec2i( 0,-1), vec2i(0), render_extent_i - vec2i(1)), 0);
        let d_d_raw = textureLoad(current_depth, clamp(r_pixel + vec2i( 0, 1), vec2i(0), render_extent_i - vec2i(1)), 0);
        d_l_eye = select(-1.0, linear_eye_depth(d_l_raw), d_l_raw < 1.0);
        d_r_eye = select(-1.0, linear_eye_depth(d_r_raw), d_r_raw < 1.0);
        d_u_eye = select(-1.0, linear_eye_depth(d_u_raw), d_u_raw < 1.0);
        d_d_eye = select(-1.0, linear_eye_depth(d_d_raw), d_d_raw < 1.0);
        let dx_l = select(1.0e9, abs(d_l_eye - eye_depth), d_l_eye > 0.0);
        let dx_r = select(1.0e9, abs(d_r_eye - eye_depth), d_r_eye > 0.0);
        let min_dx_raw = min(dx_l, dx_r);
        min_dx = select(0.0, min(min_dx_raw, eye_depth * 0.5), min_dx_raw < 1.0e8);
        let dy_u = select(1.0e9, abs(d_u_eye - eye_depth), d_u_eye > 0.0);
        let dy_d = select(1.0e9, abs(d_d_eye - eye_depth), d_d_eye > 0.0);
        let min_dy_raw = min(dy_u, dy_d);
        min_dy = select(0.0, min(min_dy_raw, eye_depth * 0.5), min_dy_raw < 1.0e8);
    }

    // Reconstruct current color (depth-aware bilinear when upscaling, exact load at native scale).
    var current_rgb = center_sample.rgb;
    var expected = select(center_sample.a, textureLoad(current_color, vel_pixel, 0).a, upscaling);
    if upscaling {
        let coord = r_pos - 0.5;
        let origin = vec2i(floor(coord));
        let sub = fract(coord);
        var accum = vec3f(0.0);
        var w_sum = 0.0;
        let depth_tol = max(max(0.06, 0.04 * eye_depth), (min_dx + min_dy) * 1.25);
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

    // Reproject temporal history + SVGF moments (M1, M2, history_len) before spatial denoising
    // so disoccluded/moving pixels automatically engage variance-guided multi-stride A-Trous.
    var prev_sum = vec3f(0.0);
    var prev_mom_sum = vec3f(0.0);
    var prev_weight = 0.0;
    var valid_taps = 0u;
    var mv_out = vec2f(0.0);
    var prev_coord = vec2f(0.0);
    var prev_subpixel = vec2f(0.0);
    if settings.history_valid != 0u && expected > 0.0 {
        let mv_render = textureLoad(motion, vel_pixel, 0).xy;
        mv_out = select(mv_render, mv_render * scale_to_output, upscaling);
        prev_coord = screen.xy + mv_out - 0.5;
        if all(prev_coord >= vec2f(-0.5)) && all(prev_coord < vec2f(output_extent_i) - 0.5) {
            let origin = vec2i(floor(prev_coord));
            prev_subpixel = fract(prev_coord);
            let slope_tol = (min_dx + min_dy) * 1.35;
            let tolerance = max(max(0.02, 0.015 * expected), slope_tol);
            if all(abs(prev_subpixel) < vec2f(1.0e-4)) {
                if all(origin >= vec2i(0)) && all(origin < output_extent_i) {
                    let old_depth = textureLoad(previous_depth, origin, 0).r;
                    if old_depth > 0.0 && abs(old_depth - expected) <= tolerance {
                        prev_sum = textureLoad(previous_color, origin, 0).rgb;
                        prev_mom_sum = textureLoad(previous_moments, origin, 0).xyz;
                        prev_weight = 1.0;
                        valid_taps = 1u;
                    }
                }
            } else {
                for (var y = 0; y <= 1; y += 1) {
                    for (var x = 0; x <= 1; x += 1) {
                        let tap = origin + vec2i(x, y);
                        if all(tap >= vec2i(0)) && all(tap < output_extent_i) {
                            let old_depth = textureLoad(previous_depth, tap, 0).r;
                            if old_depth > 0.0 && abs(old_depth - expected) <= tolerance {
                                let blend = vec2f(1.0) - abs(prev_subpixel - vec2f(f32(x), f32(y)));
                                let w = blend.x * blend.y;
                                prev_sum += w * textureLoad(previous_color, tap, 0).rgb;
                                prev_mom_sum += w * textureLoad(previous_moments, tap, 0).xyz;
                                prev_weight += w;
                                valid_taps += 1u;
                            }
                        }
                    }
                }
            }
        }
    }
    let c_luma_init = luma(current_rgb);
    let prev_mom = select(vec3f(c_luma_init, c_luma_init * c_luma_init, 0.0), prev_mom_sum / max(prev_weight, 1.0e-4), prev_weight > 0.0);
    let history_len = select(1.0, min(prev_mom.z + 1.0, 64.0), prev_weight > 0.0);
    let alpha_m = max(1.0 / history_len, 0.05);
    let m1_t = select(c_luma_init, mix(prev_mom.x, c_luma_init, alpha_m), prev_weight > 0.0);
    let m2_t = select(c_luma_init * c_luma_init, mix(prev_mom.y, c_luma_init * c_luma_init, alpha_m), prev_weight > 0.0);
    let var_t = max(m2_t - m1_t * m1_t, 0.0);

    // Fused 3x3 plane-aware normal/roughness/depth/luma bilateral RT denoiser + YCoCg Salvi variance moments
    // (m1_ycc, m2_ycc) + isolated rough-surface firefly suppression + roughness-adaptive specular preservation
    // + SVGF variance-guided disocclusion-adaptive stride-2/stride-4 A-Trous.
    let center_ycc = rgb_to_ycocg(center_sample.rgb);
    var m1_ycc = center_ycc;
    var m2_ycc = center_ycc * center_ycc;
    var have_moments = false;
    if settings.denoise_strength > 0.001 && center_depth < 1.0 {
        let c_luma = c_luma_init;
        // Protect super-bright emissive cores and embers (> 2.2 HDR) from bleeding onto adjacent dark silhouettes.
        if c_luma <= 2.2 {
            have_moments = true;
            let c_aux = textureLoad(current_aux, r_pixel, 0);
            let c_n = normalize(c_aux.xyz * 2.0 - vec3f(1.0));
            let c_r = c_aux.w;
            let rough_denoise_w = smoothstep(0.06, 0.26, c_r);
            let inv_depth_sigma = 1.0 / max(0.012 * eye_depth, 0.006);
            let base_luma_sigma = max(0.12 * c_luma + 0.015, 0.015);
            let svgf_luma_sigma = select(base_luma_sigma, max(base_luma_sigma, sqrt(var_t) * 2.5 + 0.025), history_len < 12.0);
            let inv_luma_sigma = 1.0 / svgf_luma_sigma;
            var d_sum = current_rgb;
            var d_weight = 1.0;
            var n_luma_sum = 0.0;
            var n_luma_cnt = 0.0;
            var n_rgb_sum = vec3f(0.0);
            for (var dy = -1; dy <= 1; dy += 1) {
                for (var dx = -1; dx <= 1; dx += 1) {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let tap = clamp(r_pixel + vec2i(dx, dy), vec2i(0), render_extent_i - vec2i(1));
                    let tc = textureLoad(current_color, tap, 0).rgb;
                    let t_ycc = rgb_to_ycocg(tc);
                    m1_ycc += t_ycc;
                    m2_ycc += t_ycc * t_ycc;
                    if rough_denoise_w <= 0.001 {
                        continue;
                    }
                    var te = -1.0;
                    if dx == -1 && dy == 0 {
                        te = d_l_eye;
                    } else if dx == 1 && dy == 0 {
                        te = d_r_eye;
                    } else if dx == 0 && dy == -1 {
                        te = d_u_eye;
                    } else if dx == 0 && dy == 1 {
                        te = d_d_eye;
                    } else {
                        let td = textureLoad(current_depth, tap, 0);
                        if td < 1.0 {
                            te = linear_eye_depth(td);
                        }
                    }
                    if te <= 0.0 {
                        continue;
                    }
                    let t_luma = luma(tc);
                    if t_luma > 2.2 {
                        continue;
                    }
                    let plane_delta = abs(f32(dx)) * min_dx + abs(f32(dy)) * min_dy;
                    let depth_d = max(abs(te - eye_depth) - plane_delta * 1.15, 0.0) * inv_depth_sigma;
                    if depth_d > 4.0 {
                        continue;
                    }
                    n_luma_sum += t_luma;
                    n_rgb_sum += tc;
                    n_luma_cnt += 1.0;
                    let luma_d = abs(t_luma - c_luma) * inv_luma_sigma;
                    if luma_d > 4.0 {
                        continue;
                    }
                    let t_aux = textureLoad(current_aux, tap, 0);
                    let t_n = normalize(t_aux.xyz * 2.0 - vec3f(1.0));
                    let dn = max(dot(c_n, t_n), 0.0);
                    let dn2 = dn * dn;
                    let dn4 = dn2 * dn2;
                    let dn8 = dn4 * dn4;
                    let dn16 = dn8 * dn8;
                    let w_normal = dn16 * dn16;
                    let rough_d = abs(t_aux.w - c_r) * (1.0 / 0.12);
                    let w_exp = exp(-(rough_d + depth_d + luma_d));
                    let w_spatial = select(0.5, 0.75, dx == 0 || dy == 0);
                    let w = w_normal * w_exp * w_spatial * settings.denoise_strength;
                    d_sum += tc * w;
                    d_weight += w;
                }
            }
            // Isolated single-pixel RT firefly suppression on rough surfaces (preserves mirror glints & emissives).
            if c_r >= 0.14 && n_luma_cnt >= 4.0 && settings.denoise_strength > 0.20 {
                let n_mean_luma = n_luma_sum / n_luma_cnt;
                let firefly_thresh = max(n_mean_luma * 2.4, 0.35);
                if c_luma > firefly_thresh {
                    let clamped_c = current_rgb * (firefly_thresh / max(c_luma, 1.0e-4));
                    d_sum = d_sum - current_rgb + clamped_c;
                    let n_mean_rgb = n_rgb_sum / n_luma_cnt;
                    d_sum += n_mean_rgb * (0.65 * settings.denoise_strength);
                    d_weight += 0.65 * settings.denoise_strength;
                }
            }
            if (settings.denoise_strength > 0.65 || history_len < 6.0) && rough_denoise_w > 0.001 {
                let atrous_offsets = array<vec2i, 4>(
                    vec2i(2, 0), vec2i(-2, 0), vec2i(0, 2), vec2i(0, -2),
                );
                for (var ai = 0u; ai < 4u; ai += 1u) {
                    let off = atrous_offsets[ai];
                    let tap = clamp(r_pixel + off, vec2i(0), render_extent_i - vec2i(1));
                    let td = textureLoad(current_depth, tap, 0);
                    if td >= 1.0 { continue; }
                    let tc = textureLoad(current_color, tap, 0).rgb;
                    let t_luma = luma(tc);
                    if t_luma > 2.2 { continue; }
                    let luma_d = abs(t_luma - c_luma) * inv_luma_sigma;
                    if luma_d > 4.0 { continue; }
                    let te = linear_eye_depth(td);
                    let plane_delta = abs(f32(off.x)) * min_dx + abs(f32(off.y)) * min_dy;
                    let depth_d = max(abs(te - eye_depth) - plane_delta * 1.15, 0.0) * inv_depth_sigma;
                    if depth_d > 4.0 { continue; }
                    let t_aux = textureLoad(current_aux, tap, 0);
                    let t_n = normalize(t_aux.xyz * 2.0 - vec3f(1.0));
                    let dn = max(dot(c_n, t_n), 0.0);
                    let dn2 = dn * dn;
                    let dn4 = dn2 * dn2;
                    let dn8 = dn4 * dn4;
                    let dn16 = dn8 * dn8;
                    let w_normal = dn16 * dn16;
                    let rough_d = abs(t_aux.w - c_r) * (1.0 / 0.12);
                    let w = w_normal * exp(-(rough_d + depth_d + luma_d)) * 0.50 * settings.denoise_strength;
                    d_sum += tc * w;
                    d_weight += w;
                }
            }
            // Disocclusion-adaptive wide stride-4 SVGF A-Trous (only on fresh/moving pixels; 0 cost when settled).
            if history_len < 5.0 && settings.denoise_strength > 0.25 && rough_denoise_w > 0.05 {
                let disocc_w = clamp((5.0 - history_len) * 0.25, 0.0, 1.0) * settings.denoise_strength;
                let wide_offsets = array<vec2i, 4>(
                    vec2i(4, 0), vec2i(-4, 0), vec2i(0, 4), vec2i(0, -4),
                );
                for (var wi = 0u; wi < 4u; wi += 1u) {
                    let off = wide_offsets[wi];
                    let tap = clamp(r_pixel + off, vec2i(0), render_extent_i - vec2i(1));
                    let td = textureLoad(current_depth, tap, 0);
                    if td >= 1.0 { continue; }
                    let tc = textureLoad(current_color, tap, 0).rgb;
                    let t_luma = luma(tc);
                    if t_luma > 2.2 { continue; }
                    let luma_d = abs(t_luma - c_luma) * inv_luma_sigma * 0.75;
                    if luma_d > 4.0 { continue; }
                    let te = linear_eye_depth(td);
                    let plane_delta = abs(f32(off.x)) * min_dx + abs(f32(off.y)) * min_dy;
                    let depth_d = max(abs(te - eye_depth) - plane_delta * 1.25, 0.0) * inv_depth_sigma;
                    if depth_d > 4.0 { continue; }
                    let t_aux = textureLoad(current_aux, tap, 0);
                    let t_n = normalize(t_aux.xyz * 2.0 - vec3f(1.0));
                    let dn = max(dot(c_n, t_n), 0.0);
                    let dn2 = dn * dn;
                    let dn4 = dn2 * dn2;
                    let dn8 = dn4 * dn4;
                    let dn16 = dn8 * dn8;
                    let w_normal = dn16 * dn16;
                    let rough_d = abs(t_aux.w - c_r) * (1.0 / 0.12);
                    let w = w_normal * exp(-(rough_d + depth_d + luma_d)) * 0.45 * disocc_w;
                    d_sum += tc * w;
                    d_weight += w;
                }
            }
            let denoised_rgb = d_sum / d_weight;
            current_rgb = mix(current_rgb, denoised_rgb, rough_denoise_w);
        }
    }

    var result = current_rgb;
    if prev_weight > 0.0 {
        // Salvi (2016) YCoCg chromatic variance-clipped progressive temporal accumulation:
        // tight 1.25-sigma clamp on moving pixels (zero ghosting), wide 3.5-sigma with
        // static variance floor on settled pixels to eliminate asymmetric penumbra clamp bias.
        if !have_moments {
            for (var y = -1; y <= 1; y += 1) {
                for (var x = -1; x <= 1; x += 1) {
                    if x == 0 && y == 0 {
                        continue;
                    }
                    let tap = clamp(r_pixel + vec2i(x, y), vec2i(0), render_extent_i - vec2i(1));
                    let t_ycc = rgb_to_ycocg(textureLoad(current_color, tap, 0).rgb);
                    m1_ycc += t_ycc;
                    m2_ycc += t_ycc * t_ycc;
                }
            }
        }
        m1_ycc /= 9.0;
        let sigma_ycc = sqrt(max(m2_ycc / 9.0 - m1_ycc * m1_ycc, vec3f(0.0)));
        let motion_t = clamp(length(mv_out) * 2.5, 0.0, 1.0);
        let static_t = 1.0 - motion_t;
        let y_floor = (max(m1_ycc.x, 0.0) * 0.045 + 0.004) * static_t;
        let c_floor = (max(m1_ycc.x, 0.0) * 0.030 + 0.003) * static_t;
        let sigma_eff = max(sigma_ycc, vec3f(y_floor, c_floor, c_floor));
        let gamma = mix(3.5, 1.25, motion_t);
        let low_ycc = m1_ycc - gamma * sigma_eff;
        let high_ycc = m1_ycc + gamma * sigma_eff;
        var raw_history = prev_sum / prev_weight;
        if valid_taps == 4u && any(abs(prev_subpixel) > vec2f(1.0e-4)) {
            raw_history = sample_prev_catmull_rom(prev_coord, output_extent_i);
        }
        let clamped_ycc = clamp(rgb_to_ycocg(raw_history), low_ycc, high_ycc);
        let history = max(ycocg_to_rgb(clamped_ycc), vec3f(0.0));
        let blend_cap = select(mix(0.98, 0.875, motion_t), 0.915, upscaling);
        result = mix(current_rgb, history, blend_cap * prev_weight);
    }

    var mapped_hdr = max(result, vec3f(0.0));
    if settings.vignette_intensity > 0.0001 {
        let uv_n = (screen.xy / max(settings.output_extent, vec2f(1.0))) * 2.0 - vec2f(1.0);
        let h_over_w = settings.output_extent.y / max(settings.output_extent.x, 1.0);
        let scale = sqrt(2.0) / sqrt(1.0 + h_over_w * h_over_w);
        let vp = vec2f(uv_n.x, uv_n.y * h_over_w) * (scale * settings.vignette_intensity);
        let v_mask = 1.0 / pow(1.0 + dot(vp, vp), 2.0);
        mapped_hdr *= v_mask;
    }
    let c = mapped_hdr * abs(settings.tone_map_exposure);
    var mapped: vec3f;
    if settings.tone_map_exposure < 0.0 {
        mapped = clamp((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14), vec3f(0.0), vec3f(1.0));
    } else {
        mapped = c / (c + vec3f(1.0));
    }
    return Resolved(vec4f(result, 1.0), eye_depth, vec4f(mapped, 1.0), vec4f(m1_t, m2_t, history_len, var_t));
}
