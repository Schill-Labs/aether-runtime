struct Level {
    origin: vec3<i32>,
    edge: i32,
    spacing: f32,
    offset: u32,
    padding: vec2<u32>,
}

struct RayInput {
    origin_min: vec4<f32>,
    direction_max: vec4<f32>,
}

struct TraceResult {
    position_distance: vec4<f32>,
    normal_tolerance: vec4<f32>,
    // 0 miss, 1 hit, 2 uncovered, 3 step limit.
    status: vec4<u32>,
}

struct Settings {
    level_count: u32,
    max_steps: u32,
    mesh_error: f32,
    padding: u32,
}

@group(0) @binding(0) var<uniform> settings: Settings;
@group(0) @binding(1) var<storage, read> levels: array<Level>;
@group(0) @binding(2) var<storage, read> distances: array<f32>;
@group(0) @binding(3) var<storage, read> rays: array<RayInput>;
@group(0) @binding(4) var<storage, read_write> results: array<TraceResult>;

fn load_cell(level: Level, cell: vec3<i32>) -> f32 {
    let wrapped = vec3<u32>(cell & vec3<i32>(level.edge - 1));
    let edge = u32(level.edge);
    return distances[level.offset + (wrapped.z * edge + wrapped.y) * edge + wrapped.x];
}

fn last_cell(level: Level) -> vec3<i32> {
    return level.origin + vec3<i32>(level.edge - 1);
}

fn contains_cell(level: Level, p: vec3<f32>) -> bool {
    return all(p >= vec3<f32>(level.origin)) && all(p <= vec3<f32>(last_cell(level)));
}

fn filtered_distance(level: Level, p: vec3<f32>) -> f32 {
    let lo = min(vec3<i32>(floor(p)), last_cell(level) - vec3<i32>(1));
    let f = p - vec3<f32>(lo);
    let a = mix(load_cell(level, lo), load_cell(level, lo + vec3<i32>(1, 0, 0)), f.x);
    let b = mix(load_cell(level, lo + vec3<i32>(0, 1, 0)), load_cell(level, lo + vec3<i32>(1, 1, 0)), f.x);
    let c = mix(load_cell(level, lo + vec3<i32>(0, 0, 1)), load_cell(level, lo + vec3<i32>(1, 0, 1)), f.x);
    let d = mix(load_cell(level, lo + vec3<i32>(0, 1, 1)), load_cell(level, lo + vec3<i32>(1, 1, 1)), f.x);
    return mix(mix(a, b, f.y), mix(c, d, f.y), f.z);
}

fn gradient(level: Level, p: vec3<f32>, center: f32, direction: vec3<f32>) -> vec3<f32> {
    var difference = vec3<f32>(0.0);
    for (var axis = 0u; axis < 3u; axis++) {
        var delta = vec3<f32>(0.0);
        delta[axis] = 1.0;
        var lo = center;
        var hi = center;
        if contains_cell(level, p - delta) {
            lo = filtered_distance(level, p - delta);
        }
        if contains_cell(level, p + delta) {
            hi = filtered_distance(level, p + delta);
        }
        difference[axis] = hi - lo;
    }
    if dot(difference, difference) <= 0.0 {
        return -direction;
    }
    let normal = normalize(difference);
    return select(normal, -normal, dot(normal, direction) > 0.0);
}

fn no_hit(status: u32) -> TraceResult {
    return TraceResult(vec4<f32>(0.0), vec4<f32>(0.0), vec4<u32>(status, 0u, 0u, 0u));
}

fn march(ray: RayInput) -> TraceResult {
    if settings.level_count == 0u {
        return no_hit(2u);
    }
    let outer = levels[settings.level_count - 1u];
    let low = vec3<f32>(outer.origin) * outer.spacing;
    let high = vec3<f32>(last_cell(outer)) * outer.spacing;
    let origin = ray.origin_min.xyz;
    let direction = ray.direction_max.xyz;
    var near = ray.origin_min.w;
    var far = ray.direction_max.w;
    for (var axis = 0u; axis < 3u; axis++) {
        if direction[axis] == 0.0 {
            if origin[axis] < low[axis] || origin[axis] > high[axis] {
                return no_hit(2u);
            }
        } else {
            let a = (low[axis] - origin[axis]) / direction[axis];
            let b = (high[axis] - origin[axis]) / direction[axis];
            near = max(near, min(a, b));
            far = min(far, max(a, b));
            if near > far {
                return no_hit(2u);
            }
        }
    }

    let miss = select(0u, 2u, near > ray.origin_min.w || far < ray.direction_max.w);
    var t = near;
    for (var step = 0u; step < settings.max_steps; step++) {
        let p = clamp(origin + direction * t, low, high);
        var chosen = outer;
        var cell = clamp(p / outer.spacing, vec3<f32>(outer.origin), vec3<f32>(last_cell(outer)));
        for (var i = 0u; i + 1u < settings.level_count; i++) {
            let candidate = levels[i];
            let c = p / candidate.spacing;
            if contains_cell(candidate, c) {
                chosen = candidate;
                cell = c;
                break;
            }
        }
        let d = filtered_distance(chosen, cell);
        let tolerance = settings.mesh_error + 0.8660254 * chosen.spacing;
        if abs(d) <= tolerance {
            let n = gradient(chosen, cell, d, direction);
            return TraceResult(vec4<f32>(p, t), vec4<f32>(n, tolerance), vec4<u32>(1u, 0u, 0u, 0u));
        }
        t += max(abs(d) - tolerance, chosen.spacing * 0.125);
        if t > far {
            return no_hit(miss);
        }
    }
    return no_hit(3u);
}

@compute @workgroup_size(64)
fn trace_clipmap(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&rays) && id.x < arrayLength(&results) {
        results[id.x] = march(rays[id.x]);
    }
}
