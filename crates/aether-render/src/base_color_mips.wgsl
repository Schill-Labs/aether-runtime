@group(0) @binding(0) var source_level: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4<f32> {
    let positions = array(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3));
    return vec4f(positions[vertex], 0, 1);
}

@fragment
fn fs_main(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let src = textureDimensions(source_level);
    let dst = max(src / 2u, vec2u(1));
    // Measure overlap in integer fractions of a source texel so odd edges keep their energy.
    let start = vec2u(pixel.xy) * src;
    let end = start + src;
    let first = start / dst;
    let last = (end - vec2u(1)) / dst;
    var sum = vec3f(0);
    for (var y = first.y; y <= last.y; y++) {
        for (var x = first.x; x <= last.x; x++) {
            let p = vec2u(x, y);
            let coverage = min(end, (p + vec2u(1)) * dst) - max(start, p * dst);
            sum += textureLoad(source_level, vec2i(p), 0).rgb * f32(coverage.x * coverage.y);
        }
    }
    // The sRGB source and render-target views perform decoding and encoding.
    return vec4f(sum / f32(src.x * src.y), 1);
}
