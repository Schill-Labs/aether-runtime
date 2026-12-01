struct Resolve {
    depth_range: vec2f,
    jitter_delta: vec2f,
    history_valid: u32,
    tone_map_exposure: f32,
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

@fragment
fn fs_main(@builtin(position) screen: vec4f) -> Resolved {
    let pixel = vec2i(screen.xy);
    let extent = vec2i(textureDimensions(current_color));
    let current = textureLoad(current_color, pixel, 0);
    let depth = textureLoad(current_depth, pixel, 0);
    if depth >= 1.0 {
        // The authored background is already in display-linear space.
        return Resolved(vec4f(current.rgb, 1.0), 0.0, vec4f(current.rgb, 1.0));
    }
    let near = settings.depth_range.x;
    let far = settings.depth_range.y;
    let eye_depth = near * far / (far - depth * (far - near));
    var result = current.rgb;
    let expected = current.a;
    if settings.history_valid != 0u && expected > 0.0 {
        // Motion is unjittered previous minus current in render-pixel coordinates.
        let coord = screen.xy + textureLoad(motion, pixel, 0).xy + settings.jitter_delta - 0.5;
        if all(coord >= vec2f(-0.5)) && all(coord < vec2f(extent) - 0.5) {
            let origin = vec2i(floor(coord));
            let subpixel = fract(coord);
            let tolerance = max(0.02, 0.015 * expected);
            var sum = vec3f(0.0);
            var weight = 0.0;
            for (var y = 0; y <= 1; y += 1) {
                for (var x = 0; x <= 1; x += 1) {
                    let tap = origin + vec2i(x, y);
                    if all(tap >= vec2i(0)) && all(tap < extent) {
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
                var low = current.rgb;
                var high = current.rgb;
                for (var y = -1; y <= 1; y += 1) {
                    for (var x = -1; x <= 1; x += 1) {
                        let tap = clamp(pixel + vec2i(x, y), vec2i(0), extent - vec2i(1));
                        let color = textureLoad(current_color, tap, 0).rgb;
                        low = min(low, color);
                        high = max(high, color);
                    }
                }
                let history = clamp(sum / weight, low, high);
                result = mix(current.rgb, history, 0.875 * weight);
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
