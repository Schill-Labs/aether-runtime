struct Grid {
    origin_spacing: vec4<f32>,
    dimensions: vec3<u32>,
    visibility_bias: f32,
}

struct Probe {
    // RGB cosine-convolved SH, ordered as in evaluate_sh.
    sh: array<vec4<f32>, 9>,
    populated: vec4<u32>,
}

struct Texel {
    radiance: vec4<f32>,
    moments: vec2<f32>,
    padding: vec2<f32>,
}

struct Query {
    position: vec4<f32>,
    // xyz is normalized. w selects irradiance (0) or directional radiance (nonzero).
    direction_mode: vec4<f32>,
}

@group(0) @binding(0) var<uniform> grid: Grid;
@group(0) @binding(1) var<storage, read> probes: array<Probe>;
@group(0) @binding(2) var<storage, read> octahedra: array<Texel>;
@group(0) @binding(3) var<storage, read> queries: array<Query>;
// RGB output; alpha is one only when enough visible probes contribute.
@group(0) @binding(4) var<storage, read_write> results: array<vec4<f32>>;

fn oct_encode(direction: vec3<f32>) -> vec2<f32> {
    let q = direction / dot(abs(direction), vec3<f32>(1.0));
    if q.z >= 0.0 {
        return q.xy;
    }
    let signs = select(vec2<f32>(1.0), vec2<f32>(-1.0), q.xy < vec2<f32>(0.0));
    return (vec2<f32>(1.0) - abs(q.yx)) * signs;
}

fn oct_texel(index: u32, coordinates: vec2<i32>) -> Texel {
    var p = coordinates;
    if p.x < 0 || p.x >= 8 {
        p.x = clamp(p.x, 0, 7);
        p.y = 7 - p.y;
    }
    if p.y < 0 || p.y >= 8 {
        p.x = 7 - p.x;
        p.y = clamp(p.y, 0, 7);
    }
    return octahedra[index * 64u + u32(p.y * 8 + p.x)];
}

fn interpolate(a: Texel, b: Texel, f: f32) -> Texel {
    return Texel(mix(a.radiance, b.radiance, f), mix(a.moments, b.moments, f), vec2<f32>(0.0));
}

fn directional(index: u32, direction: vec3<f32>) -> Texel {
    let p = (oct_encode(direction) * 0.5 + vec2<f32>(0.5)) * 8.0 - vec2<f32>(0.5);
    let low = vec2<i32>(floor(p));
    let f = fract(p);
    let a = interpolate(oct_texel(index, low), oct_texel(index, low + vec2<i32>(1, 0)), f.x);
    let b = interpolate(oct_texel(index, low + vec2<i32>(0, 1)), oct_texel(index, low + vec2<i32>(1, 1)), f.x);
    return interpolate(a, b, f.y);
}

fn evaluate_sh(index: u32, n: vec3<f32>) -> vec3<f32> {
    let basis = array<f32, 9>(
        0.2820948,
        0.48860252 * n.y, 0.48860252 * n.z, 0.48860252 * n.x,
        1.0925485 * n.x * n.y, 1.0925485 * n.y * n.z, 0.31539157 * (3.0 * n.z * n.z - 1.0),
        1.0925485 * n.x * n.z, 0.54627424 * (n.x * n.x - n.y * n.y),
    );
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < 9u; i++) {
        sum += probes[index].sh[i].rgb * basis[i];
    }
    return max(sum, vec3<f32>(0.0));
}

fn gather(query: Query) -> vec4<f32> {
    let position = query.position.xyz;
    let vector = query.direction_mode.xyz;
    let radiance_mode = query.direction_mode.w != 0.0;
    let spacing = grid.origin_spacing.w;
    let grid_position = (position - grid.origin_spacing.xyz) / spacing;
    var low = vec3<u32>(0u);
    var f = vec3<f32>(0.0);
    for (var axis = 0u; axis < 3u; axis++) {
        let dimension = grid.dimensions[axis];
        if dimension == 1u {
            if abs(grid_position[axis]) > 0.5 {
                return vec4<f32>(0.0);
            }
        } else {
            let last = f32(dimension - 1u);
            let p = grid_position[axis];
            if p < -0.0001 || p > last + 0.0001 {
                return vec4<f32>(0.0);
            }
            low[axis] = min(u32(clamp(p, 0.0, last)), dimension - 2u);
            f[axis] = clamp(p, 0.0, last) - f32(low[axis]);
        }
    }
    var rgb = vec3<f32>(0.0);
    var total = 0.0;
    var visible = 0.0;
    for (var i = 0u; i < 8u; i++) {
        let offset = vec3<u32>(i & 1u, (i >> 1u) & 1u, i >> 2u);
        let weights = select(vec3<f32>(1.0) - f, f, offset == vec3<u32>(1u));
        let spatial = weights.x * weights.y * weights.z;
        if spatial == 0.0 {
            continue;
        }
        let cell = low + offset;
        let index = (cell.z * grid.dimensions.y + cell.y) * grid.dimensions.x + cell.x;
        if probes[index].populated.x == 0u {
            continue;
        }
        let delta = position - (grid.origin_spacing.xyz + vec3<f32>(cell) * spacing);
        let distance = length(delta);
        var visibility = 1.0;
        var facing = 1.0;
        if distance > 0.0 {
            let direction = delta / distance;
            let moments = directional(index, direction).moments;
            let excess = max(distance - grid.visibility_bias - moments.x, 0.0);
            if excess > 0.0 {
                let variance = max(moments.y - moments.x * moments.x, grid.visibility_bias * grid.visibility_bias);
                let bound = variance / max(variance + excess * excess, 1.0e-30);
                visibility = bound * bound * bound;
            }
            if !radiance_mode {
                let hemisphere = 0.5 - 0.5 * dot(direction, vector);
                facing = hemisphere * hemisphere;
            }
        }
        var value = vec3<f32>(0.0);
        if radiance_mode {
            value = directional(index, vector).radiance.rgb;
        } else {
            value = evaluate_sh(index, vector);
        }
        let weight = spatial * visibility * facing;
        visible += spatial * visibility;
        total += weight;
        rgb += value * weight;
    }
    if visible >= 0.05 && total > 0.000001 {
        let value = rgb / total;
        return vec4<f32>(select(value, clamp(value, vec3<f32>(0.0), vec3<f32>(1.0e36)), radiance_mode), 1.0);
    }
    return vec4<f32>(0.0);
}

@compute @workgroup_size(64)
fn gather_world(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&queries) && id.x < arrayLength(&results) {
        results[id.x] = gather(queries[id.x]);
    }
}
