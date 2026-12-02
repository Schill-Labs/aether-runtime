struct Params {
    size: u32,
    mode: u32,
    samples: u32,
    roughness: f32,
};

@group(0) @binding(0) var panorama: texture_2d<f32>;
@group(0) @binding(1) var panorama_sampler: sampler;
@group(0) @binding(2) var output_cube: texture_storage_2d_array<rgba16float, write>;
@group(0) @binding(3) var<uniform> params: Params;

const PI = 3.141592653589793;

fn face_direction(face: u32, uv: vec2f) -> vec3f {
    switch face {
        case 0u: { return vec3f(1.0, -uv.y, -uv.x); }
        case 1u: { return vec3f(-1.0, -uv.y, uv.x); }
        case 2u: { return vec3f(uv.x, 1.0, uv.y); }
        case 3u: { return vec3f(uv.x, -1.0, -uv.y); }
        case 4u: { return vec3f(uv.x, -uv.y, 1.0); }
        default: { return vec3f(-uv.x, -uv.y, -1.0); }
    }
}

fn radiance(direction: vec3f) -> vec3f {
    let azimuth = select(0.0, atan2(direction.z, direction.x),
        abs(direction.x) + abs(direction.z) > 0.00001);
    let uv = vec2f(0.5 + azimuth / (2.0 * PI), 0.5 - asin(clamp(direction.y, -1.0, 1.0)) / PI);
    return textureSampleLevel(panorama, panorama_sampler, uv, 0.0).rgb;
}

@compute @workgroup_size(8, 8)
fn prefilter(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= params.size || id.y >= params.size {
        return;
    }
    let uv = 2.0 * (vec2f(id.xy) + 0.5) / f32(params.size) - 1.0;
    let normal = normalize(face_direction(id.z, uv));
    var result = radiance(normal);
    if params.samples > 0u {
        let up = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(normal.y) > 0.99);
        let right = normalize(cross(up, normal));
        let tangent = cross(normal, right);
        var sum = vec3f(0.0);
        var weight = 0.0;
        for (var i = 0u; i < params.samples; i += 1u) {
            var phi = 2.0 * PI * (f32(i) + 0.5) / f32(params.samples);
            var xi = (f32(reverseBits(i)) + 0.5) * 2.3283064365386963e-10;
            if params.mode == 0u {
                let ny = 32u;
                let nx = max(params.samples / ny, 1u);
                let ix = i % nx;
                let iy = i / nx;
                phi = 2.0 * PI * (f32(ix) + 0.5) / f32(nx);
                xi = (f32(iy) + 0.5) / f32(ny);
            }
            var cos_theta = sqrt(max(0.0, 1.0 - xi));
            if params.mode == 1u {
                let alpha = params.roughness * params.roughness;
                cos_theta = sqrt((1.0 - xi) / (1.0 + (alpha * alpha - 1.0) * xi));
            }
            let radial = sqrt(max(0.0, 1.0 - cos_theta * cos_theta));
            let direction = normalize(normal * cos_theta + radial * (right * cos(phi) + tangent * sin(phi)));
            if params.mode == 0u {
                // Cosine-weighted directions integrate irradiance divided by pi.
                sum += radiance(direction);
                weight += 1.0;
            } else {
                let light = reflect(-normal, direction);
                let ndotl = max(dot(normal, light), 0.0);
                sum += radiance(light) * ndotl;
                weight += ndotl;
            }
        }
        result = sum / max(weight, 0.0001);
    }
    textureStore(output_cube, vec2i(id.xy), i32(id.z), vec4f(result, 1.0));
}
