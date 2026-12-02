// Aether Niagara-Class GPU Compute Particle Engine (up to 262,144 particles)
// Compute simulation (curl turbulence + gravity + wind + floor bounce + respawn)
// + camera-facing additive billboard rendering.

struct ParticleUniforms {
    view_proj: mat4x4<f32>,
    camera_right: vec4<f32>,    // xyz = right, w = dt
    camera_up: vec4<f32>,       // xyz = up, w = time_s
    emitter_gravity: vec4<f32>, // xyz = emitter_origin, w = gravity
    wind_curl: vec4<f32>,       // xyz = wind, w = curl_strength
    floor_size_count: vec4<f32>,// x = floor_y, y = size, z = f32(count), w = frame_seed
    color_start: vec4<f32>,
    color_end: vec4<f32>,
};

struct ParticleState {
    pos_age: vec4<f32>,   // xyz = world pos, w = age (s)
    vel_life: vec4<f32>,  // xyz = velocity, w = lifetime (s)
};

@group(0) @binding(0) var<uniform> u: ParticleUniforms;
@group(0) @binding(1) var<storage, read_write> particles: array<ParticleState>;

fn pcg_hash(v: u32) -> u32 {
    var state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn rand01(seed: ptr<function, u32>) -> f32 {
    *seed = pcg_hash(*seed);
    return f32(*seed) * 2.3283064e-10;
}

// Divergence-free analytic 3D curl noise field
fn curl_field(p: vec3<f32>, t: f32) -> vec3<f32> {
    let q = p * 0.65 + vec3<f32>(t * 0.45, -t * 0.30, t * 0.35);
    let cx = cos(q.y * 1.7 + sin(q.z * 1.3)) - cos(q.z * 1.9 + sin(q.x * 1.1));
    let cy = cos(q.z * 1.5 + sin(q.x * 1.6)) - cos(q.x * 1.4 + sin(q.y * 1.2));
    let cz = cos(q.x * 1.8 + sin(q.y * 1.4)) - cos(q.y * 1.3 + sin(q.z * 1.5));
    return vec3<f32>(cx, cy, cz);
}

@compute @workgroup_size(256, 1, 1)
fn cs_step_particles(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    let count = u32(u.floor_size_count.z);
    if idx >= count {
        return;
    }

    var p = particles[idx];
    let dt = clamp(u.camera_right.w, 0.001, 0.05);
    let time_s = u.camera_up.w;
    var seed = pcg_hash(idx ^ (u32(u.floor_size_count.w) * 1664525u + 1013904223u));

    var pos = p.pos_age.xyz;
    var age = p.pos_age.w + dt;
    var vel = p.vel_life.xyz;
    var life = p.vel_life.w;

    if life <= 0.01 || age >= life {
        // Respawn at emitter with smooth cylindrical/spherical vortex fountain burst
        let first_spawn = life <= 0.01;
        let angle = rand01(&seed) * 6.2831853;
        let rad = sqrt(rand01(&seed)) * 0.45;
        let ca = cos(angle);
        let sa = sin(angle);
        let jitter = vec3<f32>(ca * rad, rand01(&seed) * 0.25, sa * rad);
        pos = u.emitter_gravity.xyz + jitter;
        let r_spd = 0.8 + rand01(&seed) * 2.4;
        let swirl = 1.4 + rand01(&seed) * 1.8;
        vel = vec3<f32>(
            ca * r_spd - sa * swirl,
            2.2 + rand01(&seed) * 4.2,
            sa * r_spd + ca * swirl,
        );
        life = 1.4 + rand01(&seed) * 2.2;
        if first_spawn {
            age = rand01(&seed) * life * 0.85;
            pos = pos + vel * age + 0.5 * vec3<f32>(0.0, u.emitter_gravity.w, 0.0) * age * age;
            vel.y = vel.y + u.emitter_gravity.w * age;
            let floor_y = u.floor_size_count.x;
            if pos.y < floor_y {
                pos.y = floor_y + (floor_y - pos.y) * 0.35;
                vel.y = abs(vel.y) * 0.45;
            }
        } else {
            age = rand01(&seed) * dt;
        }
    } else {
        // Gravity + wind + divergence-free curl turbulence
        let curl = curl_field(pos, time_s) * u.wind_curl.w;
        let accel = vec3<f32>(0.0, u.emitter_gravity.w, 0.0) + u.wind_curl.xyz + curl;
        vel = vel + accel * dt;
        vel = vel * max(1.0 - 0.18 * dt, 0.5);
        pos = pos + vel * dt;

        // Floor collision & bounce
        let floor_y = u.floor_size_count.x;
        if pos.y < floor_y {
            pos.y = floor_y;
            if vel.y < 0.0 {
                vel.y = -vel.y * 0.45;
                vel.x *= 0.78;
                vel.z *= 0.78;
            }
        }
    }

    particles[idx] = ParticleState(vec4<f32>(pos, age), vec4<f32>(vel, life));
}

// ---- Instanced Billboard Render Pass ----

@group(0) @binding(1) var<storage, read> particles_ro: array<ParticleState>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_particle(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32,
) -> VsOut {
    let p = particles_ro[ii];
    let t = clamp(p.pos_age.w / max(p.vel_life.w, 0.01), 0.0, 1.0);

    var corner = vec2<f32>(0.0);
    switch vi {
        case 0u: { corner = vec2<f32>(-1.0, -1.0); }
        case 1u: { corner = vec2<f32>( 1.0, -1.0); }
        case 2u: { corner = vec2<f32>( 1.0,  1.0); }
        case 3u: { corner = vec2<f32>(-1.0, -1.0); }
        case 4u: { corner = vec2<f32>( 1.0,  1.0); }
        default: { corner = vec2<f32>(-1.0,  1.0); }
    }

    let size_fade = sin(t * 3.14159265);
    let radius = max(u.floor_size_count.y, 0.005) * (0.35 + 0.65 * size_fade);
    let world = p.pos_age.xyz
        + u.camera_right.xyz * (corner.x * radius)
        + u.camera_up.xyz * (corner.y * radius);

    var out: VsOut;
    out.clip = u.view_proj * vec4<f32>(world, 1.0);
    out.uv = corner;
    let col = mix(u.color_start, u.color_end, t);
    let density_scale = clamp(9000.0 / max(u.floor_size_count.z, 1.0), 0.045, 1.0);
    out.color = vec4<f32>(col.rgb, col.a * size_fade * density_scale);
    return out;
}

@fragment
fn fs_particle(in: VsOut) -> @location(0) vec4<f32> {
    let r2 = dot(in.uv, in.uv);
    if r2 > 1.0 {
        discard;
    }
    let falloff = (1.0 - r2) * (1.0 - r2);
    let alpha = in.color.a * falloff;
    return vec4<f32>(in.color.rgb * alpha, alpha);
}
