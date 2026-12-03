//! TraceSeal — agent-first hybrid ray / path tracing.
//!
//! **Not Lumen.** Real rays against instance OBBs with labeled backends:
//! - [`RtBackend::HwRayQuery`] — wgpu `EXPERIMENTAL_RAY_QUERY` when the adapter allows
//! - [`RtBackend::ComputeRt`] — WGSL compute AABB/OBB traversal (lavapipe / any compute)
//! - [`RtBackend::CpuFallback`] — CPU path tracer (stub / reference / no GPU)
//!
//! Modes: hard/soft shadows (hybrid) or 1-bounce path. Deterministic seed for agent verify.

use crate::pbr::{Camera, Light, MeshInstance};
use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Vec3};

pub const MAX_RT_INSTANCES: u32 = 512;

/// Which TraceSeal backend produced (or will produce) RT pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RtBackend {
    Off,
    /// wgpu `Features::EXPERIMENTAL_RAY_QUERY` + BLAS/TLAS path.
    HwRayQuery,
    /// Software RT in a compute shader (works without HW RT).
    ComputeRt,
    /// CPU reference / stub — always available, labeled honestly.
    CpuFallback,
}

impl RtBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::HwRayQuery => "hw_ray_query",
            Self::ComputeRt => "compute_rt",
            Self::CpuFallback => "cpu_fallback",
        }
    }
}

/// Agent-facing TraceSeal mode. Off = raster PBR only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RtMode {
    Off,
    /// Primary hit + shadow rays (hybrid with directional light). Not GI.
    Shadows { soft_samples: u32 },
    /// Primary + shadow + one diffuse bounce.
    Bounce1 { spp: u32 },
}

impl Default for RtMode {
    fn default() -> Self {
        Self::Off
    }
}

impl RtMode {
    pub fn is_on(self) -> bool {
        !matches!(self, Self::Off)
    }

    pub fn samples(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Shadows { soft_samples } => soft_samples.max(1),
            Self::Bounce1 { spp } => spp.max(1),
        }
    }

    pub fn bounce(self) -> bool {
        matches!(self, Self::Bounce1 { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RtFrameStats {
    pub backend: RtBackend,
    pub hw_ray_query_available: bool,
    pub mode_on: bool,
    pub rays: u32,
    pub instances: u32,
}

impl Default for RtFrameStats {
    fn default() -> Self {
        Self {
            backend: RtBackend::Off,
            hw_ray_query_available: false,
            mode_on: false,
            rays: 0,
            instances: 0,
        }
    }
}

/// GPU / CPU scene box: OBB as center + half-extents + yaw (Y).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct RtBoxGpu {
    pub center: [f32; 3],
    pub half: f32,
    pub albedo: [f32; 3],
    pub yaw: f32,
    pub metallic: f32,
    pub roughness: f32,
    pub _pad: [f32; 2],
}

impl From<&MeshInstance> for RtBoxGpu {
    fn from(i: &MeshInstance) -> Self {
        Self {
            center: i.position,
            half: (i.scale * 0.5).max(1e-4),
            albedo: i.albedo,
            yaw: i.yaw,
            metallic: i.metallic,
            roughness: i.roughness.max(0.04),
            _pad: [0.0; 2],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct RtUniforms {
    pub eye: [f32; 4],
    /// Look-at point (WGSL reserves `target`).
    pub look_at: [f32; 4],
    pub up: [f32; 4],
    pub light_dir: [f32; 4],
    pub light_color: [f32; 4],
    /// width, height, fovy_rad, znear
    pub cam: [f32; 4],
    /// box_count, samples, bounce(0/1), seed
    pub params: [u32; 4],
}

pub fn build_rt_uniforms(
    camera: &Camera,
    light: &Light,
    width: u32,
    height: u32,
    box_count: u32,
    mode: RtMode,
    seed: u32,
) -> RtUniforms {
    let dir = {
        let d = Vec3::from_array(light.direction).normalize_or_zero();
        if d.length_squared() < 1e-6 {
            Vec3::new(0.0, 1.0, 0.0)
        } else {
            d
        }
    };
    RtUniforms {
        eye: [camera.eye[0], camera.eye[1], camera.eye[2], 1.0],
        look_at: [camera.target[0], camera.target[1], camera.target[2], 1.0],
        up: [camera.up[0], camera.up[1], camera.up[2], 0.0],
        light_dir: [dir.x, dir.y, dir.z, light.intensity],
        light_color: [light.color[0], light.color[1], light.color[2], 1.0],
        cam: [
            width as f32,
            height as f32,
            camera.fovy_deg.to_radians(),
            camera.znear,
        ],
        params: [
            box_count.min(MAX_RT_INSTANCES),
            mode.samples(),
            u32::from(mode.bounce()),
            seed,
        ],
    }
}

pub fn instances_to_boxes(instances: &[MeshInstance]) -> Vec<RtBoxGpu> {
    instances
        .iter()
        .take(MAX_RT_INSTANCES as usize)
        .map(RtBoxGpu::from)
        .collect()
}

/// Ray–OBB (Y-yaw) closest hit. Returns (t, normal_world, albedo, metallic, roughness).
fn intersect_obb(
    origin: Vec3,
    dir: Vec3,
    b: &RtBoxGpu,
) -> Option<(f32, Vec3, Vec3, f32, f32)> {
    let c = Vec3::from_array(b.center);
    let (s, co) = b.yaw.sin_cos();
    // world → local: R(-yaw) * (p - c)
    let rot = Mat3::from_cols(
        Vec3::new(co, 0.0, -s),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(s, 0.0, co),
    );
    let o = rot * (origin - c);
    let d = rot * dir;
    let h = Vec3::splat(b.half);
    let inv = Vec3::new(
        if d.x.abs() < 1e-8 { 1e8 } else { 1.0 / d.x },
        if d.y.abs() < 1e-8 { 1e8 } else { 1.0 / d.y },
        if d.z.abs() < 1e-8 { 1e8 } else { 1.0 / d.z },
    );
    let t0 = (-h - o) * inv;
    let t1 = (h - o) * inv;
    let tmin = t0.min(t1);
    let tmax = t0.max(t1);
    let t_enter = tmin.x.max(tmin.y).max(tmin.z);
    let t_exit = tmax.x.min(tmax.y).min(tmax.z);
    if t_exit < t_enter || t_exit < 1e-4 {
        return None;
    }
    let t = if t_enter > 1e-4 { t_enter } else { t_exit };
    if t < 1e-4 {
        return None;
    }
    let local_hit = o + d * t;
    let eps = b.half * 1e-3;
    let n_local = if (local_hit.x.abs() - b.half).abs() < eps {
        Vec3::new(local_hit.x.signum(), 0.0, 0.0)
    } else if (local_hit.y.abs() - b.half).abs() < eps {
        Vec3::new(0.0, local_hit.y.signum(), 0.0)
    } else {
        Vec3::new(0.0, 0.0, local_hit.z.signum())
    };
    // local → world normal: R(+yaw)
    let rot_w = Mat3::from_cols(
        Vec3::new(co, 0.0, s),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(-s, 0.0, co),
    );
    let n = (rot_w * n_local).normalize_or_zero();
    Some((
        t,
        n,
        Vec3::from_array(b.albedo),
        b.metallic,
        b.roughness,
    ))
}

fn closest_hit(
    origin: Vec3,
    dir: Vec3,
    boxes: &[RtBoxGpu],
    t_max: f32,
) -> Option<(f32, Vec3, Vec3, f32, f32)> {
    let mut best: Option<(f32, Vec3, Vec3, f32, f32)> = None;
    for b in boxes {
        if let Some(hit) = intersect_obb(origin, dir, b) {
            if hit.0 < t_max && best.map(|h| hit.0 < h.0).unwrap_or(true) {
                best = Some(hit);
            }
        }
    }
    best
}

fn any_hit(origin: Vec3, dir: Vec3, boxes: &[RtBoxGpu], t_max: f32) -> bool {
    for b in boxes {
        if let Some((t, ..)) = intersect_obb(origin, dir, b) {
            if t > 1e-3 && t < t_max {
                return true;
            }
        }
    }
    false
}

fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

fn rand01(state: &mut u32) -> f32 {
    *state = hash_u32(*state);
    (*state as f32) * (1.0 / 4294967296.0)
}

fn camera_ray(camera: &Camera, width: u32, height: u32, x: u32, y: u32) -> (Vec3, Vec3) {
    let eye = Vec3::from_array(camera.eye);
    let target = Vec3::from_array(camera.target);
    let up = Vec3::from_array(camera.up);
    let forward = (target - eye).normalize_or_zero();
    let right = forward.cross(up).normalize_or_zero();
    let cam_up = right.cross(forward).normalize_or_zero();
    let aspect = width as f32 / height.max(1) as f32;
    let half_h = (camera.fovy_deg.to_radians() * 0.5).tan();
    let half_w = half_h * aspect;
    let u = (2.0 * (x as f32 + 0.5) / width as f32) - 1.0;
    let v = 1.0 - (2.0 * (y as f32 + 0.5) / height as f32);
    let dir = (forward + right * (u * half_w) + cam_up * (v * half_h)).normalize_or_zero();
    (eye, dir)
}

struct DirectSurface {
    n: Vec3,
    v: Vec3,
    hit_p: Vec3,
    albedo: Vec3,
    metallic: f32,
    roughness: f32,
}

fn shade_direct(
    surface: DirectSurface,
    light: &Light,
    boxes: &[RtBoxGpu],
    soft_samples: u32,
    rng: &mut u32,
) -> Vec3 {
    let n = surface.n;
    let v = surface.v;
    let hit_p = surface.hit_p;
    let albedo = surface.albedo;
    let metallic = surface.metallic;
    let roughness = surface.roughness;
    let l_dir = Vec3::from_array(light.direction).normalize_or_zero();
    let l_col = Vec3::from_array(light.color) * light.intensity;
    let mut shadow = 0.0f32;
    let n_samp = soft_samples.max(1);
    for _ in 0..n_samp {
        let jitter = Vec3::new(rand01(rng) - 0.5, rand01(rng) - 0.5, rand01(rng) - 0.5) * 0.05;
        let l = (l_dir + jitter).normalize_or_zero();
        let origin = hit_p + n * 1e-3;
        if !any_hit(origin, l, boxes, 1e4) {
            shadow += 1.0;
        }
    }
    shadow /= n_samp as f32;
    let h = (v + l_dir).normalize_or_zero();
    let nol = n.dot(l_dir).max(0.0);
    let noh = n.dot(h).max(0.0);
    let a = roughness * roughness;
    let d = {
        let a2 = a * a;
        let denom = (noh * noh * (a2 - 1.0) + 1.0).max(1e-4);
        a2 / (std::f32::consts::PI * denom * denom)
    };
    let f0 = Vec3::splat(0.04).lerp(albedo, metallic);
    let f = f0 + (Vec3::ONE - f0) * (1.0 - v.dot(h).clamp(0.0, 1.0)).powi(5);
    let kd = (Vec3::ONE - f) * (1.0 - metallic);
    let diffuse = kd * albedo / std::f32::consts::PI;
    let spec = f * d * 0.25;
    (diffuse + spec) * l_col * nol * shadow + albedo * 0.04
}

/// CPU TraceSeal — labeled [`RtBackend::CpuFallback`]. Returns tight RGBA8 + ray count.
pub fn trace_cpu(
    width: u32,
    height: u32,
    camera: &Camera,
    light: &Light,
    instances: &[MeshInstance],
    mode: RtMode,
    seed: u32,
) -> (Vec<u8>, u32) {
    let boxes = instances_to_boxes(instances);
    let samples = mode.samples().max(1);
    let do_bounce = mode.bounce();
    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    let mut rays = 0u32;

    for y in 0..height {
        for x in 0..width {
            let mut rng = seed
                ^ hash_u32(x.wrapping_mul(1973) ^ y.wrapping_mul(9277) ^ seed.wrapping_mul(26699));
            let mut acc = Vec3::ZERO;
            for _ in 0..samples {
                let (origin, dir) = camera_ray(camera, width, height, x, y);
                rays = rays.saturating_add(1);
                if let Some((t, n, albedo, metallic, roughness)) =
                    closest_hit(origin, dir, &boxes, 1e6)
                {
                    let hit_p = origin + dir * t;
                    let v = -dir;
                    let mut col = shade_direct(
                        DirectSurface {
                            n,
                            v,
                            hit_p,
                            albedo,
                            metallic,
                            roughness,
                        },
                        light,
                        &boxes,
                        if matches!(mode, RtMode::Shadows { .. }) {
                            samples
                        } else {
                            1
                        },
                        &mut rng,
                    );
                    rays = rays.saturating_add(samples);

                    if do_bounce {
                        // Cosine-ish bounce in tangent frame
                        let r1 = rand01(&mut rng);
                        let r2 = rand01(&mut rng);
                        let phi = 2.0 * std::f32::consts::PI * r1;
                        let r = r2.sqrt();
                        let local = Vec3::new(phi.cos() * r, (1.0 - r2).max(0.0).sqrt(), phi.sin() * r);
                        let tvec = if n.y.abs() < 0.999 {
                            n.cross(Vec3::Y).normalize_or_zero()
                        } else {
                            n.cross(Vec3::X).normalize_or_zero()
                        };
                        let bvec = tvec.cross(n);
                        let bounce_dir =
                            (tvec * local.x + n * local.y + bvec * local.z).normalize_or_zero();
                        let b_origin = hit_p + n * 1e-3;
                        rays = rays.saturating_add(1);
                        if let Some((t2, n2, a2, m2, r2)) =
                            closest_hit(b_origin, bounce_dir, &boxes, 1e6)
                        {
                            let hp2 = b_origin + bounce_dir * t2;
                            let indirect = shade_direct(
                                DirectSurface {
                                    n: n2,
                                    v: -bounce_dir,
                                    hit_p: hp2,
                                    albedo: a2,
                                    metallic: m2,
                                    roughness: r2,
                                },
                                light,
                                &boxes,
                                1,
                                &mut rng,
                            );
                            rays = rays.saturating_add(1);
                            col += indirect * albedo * 0.35;
                        }
                    }
                    acc += col;
                } else {
                    // Neon void
                    acc += Vec3::new(0.06, 0.07, 0.09);
                }
            }
            acc /= samples as f32;
            let mapped = acc / (acc + Vec3::ONE);
            let i = ((y as usize * width as usize) + x as usize) * 4;
            rgba[i] = (mapped.x.clamp(0.0, 1.0) * 255.0) as u8;
            rgba[i + 1] = (mapped.y.clamp(0.0, 1.0) * 255.0) as u8;
            rgba[i + 2] = (mapped.z.clamp(0.0, 1.0) * 255.0) as u8;
            rgba[i + 3] = 255;
        }
    }
    (rgba, rays)
}

/// Estimate rays for scorecard / benches without running full frame.
pub fn estimate_rays(width: u32, height: u32, mode: RtMode) -> u32 {
    let px = width.saturating_mul(height);
    let s = mode.samples().max(1);
    match mode {
        RtMode::Off => 0,
        RtMode::Shadows { .. } => px.saturating_mul(1 + s),
        RtMode::Bounce1 { .. } => px.saturating_mul(s.saturating_mul(3)),
    }
}

/// WGSL compute TraceSeal (software OBB RT). Requires STORAGE texture binding.
pub const TRACE_SEAL_COMPUTE_WGSL: &str = r#"
struct RtUniforms {
    eye: vec4<f32>,
    look_at: vec4<f32>,
    up: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    cam: vec4<f32>,
    params: vec4<u32>,
};

struct RtBox {
    center: vec3<f32>,
    half: f32,
    albedo: vec3<f32>,
    yaw: f32,
    metallic: f32,
    roughness: f32,
    pad0: f32,
    pad1: f32,
};

@group(0) @binding(0) var<uniform> u: RtUniforms;
@group(0) @binding(1) var<storage, read> boxes: array<RtBox>;
@group(0) @binding(2) var out_tex: texture_storage_2d<rgba8unorm, write>;

fn hash(x: u32) -> u32 {
    var v = x;
    v = v ^ (v >> 16u);
    v = v * 0x7feb352du;
    v = v ^ (v >> 15u);
    v = v * 0x846ca68bu;
    return v ^ (v >> 16u);
}

fn rand(state: ptr<function, u32>) -> f32 {
    *state = hash(*state);
    return f32(*state) * (1.0 / 4294967296.0);
}

fn intersect_obb(origin: vec3<f32>, dir: vec3<f32>, b: RtBox) -> vec4<f32> {
    // returns vec4(t, nx, ny, nz); t<0 = miss
    let c = b.center;
    let s = sin(b.yaw);
    let co = cos(b.yaw);
    let op = origin - c;
    let o = vec3<f32>(co * op.x + s * op.z, op.y, -s * op.x + co * op.z);
    let d = vec3<f32>(co * dir.x + s * dir.z, dir.y, -s * dir.x + co * dir.z);
    let h = vec3<f32>(b.half);
    var inv = vec3<f32>(
        select(1.0 / d.x, 1e8, abs(d.x) < 1e-8),
        select(1.0 / d.y, 1e8, abs(d.y) < 1e-8),
        select(1.0 / d.z, 1e8, abs(d.z) < 1e-8)
    );
    let t0 = (-h - o) * inv;
    let t1 = (h - o) * inv;
    let tmin = min(t0, t1);
    let tmax = max(t0, t1);
    let t_enter = max(tmin.x, max(tmin.y, tmin.z));
    let t_exit = min(tmax.x, min(tmax.y, tmax.z));
    if (t_exit < t_enter || t_exit < 1e-4) {
        return vec4<f32>(-1.0, 0.0, 0.0, 0.0);
    }
    var t = t_enter;
    if (t < 1e-4) { t = t_exit; }
    if (t < 1e-4) {
        return vec4<f32>(-1.0, 0.0, 0.0, 0.0);
    }
    let local_hit = o + d * t;
    let eps = b.half * 1e-3;
    var n_local: vec3<f32>;
    if (abs(abs(local_hit.x) - b.half) < eps) {
        n_local = vec3<f32>(sign(local_hit.x), 0.0, 0.0);
    } else if (abs(abs(local_hit.y) - b.half) < eps) {
        n_local = vec3<f32>(0.0, sign(local_hit.y), 0.0);
    } else {
        n_local = vec3<f32>(0.0, 0.0, sign(local_hit.z));
    }
    let n = normalize(vec3<f32>(
        co * n_local.x - s * n_local.z,
        n_local.y,
        s * n_local.x + co * n_local.z
    ));
    return vec4<f32>(t, n);
}

fn any_hit(origin: vec3<f32>, dir: vec3<f32>, t_max: f32, count: u32) -> bool {
    for (var i = 0u; i < count; i++) {
        let hit = intersect_obb(origin, dir, boxes[i]);
        if (hit.x > 1e-3 && hit.x < t_max) {
            return true;
        }
    }
    return false;
}

fn closest(origin: vec3<f32>, dir: vec3<f32>, count: u32) -> vec4<f32> {
    var best_t = 1e9;
    var best_n = vec3<f32>(0.0);
    var best_i = 0xffffffffu;
    for (var i = 0u; i < count; i++) {
        let hit = intersect_obb(origin, dir, boxes[i]);
        if (hit.x > 1e-4 && hit.x < best_t) {
            best_t = hit.x;
            best_n = hit.yzw;
            best_i = i;
        }
    }
    if (best_i == 0xffffffffu) {
        return vec4<f32>(-1.0, 0.0, 0.0, 0.0);
    }
    return vec4<f32>(best_t, best_n);
}

fn shade(n: vec3<f32>, v: vec3<f32>, albedo: vec3<f32>, metallic: f32, roughness: f32,
         hit_p: vec3<f32>, count: u32, soft: u32, state: ptr<function, u32>) -> vec3<f32> {
    let l_dir = normalize(u.light_dir.xyz);
    let l_col = u.light_color.xyz * u.light_dir.w;
    var shadow = 0.0;
    let n_samp = max(soft, 1u);
    for (var s = 0u; s < n_samp; s++) {
        let jitter = vec3<f32>(rand(state) - 0.5, rand(state) - 0.5, rand(state) - 0.5) * 0.05;
        let l = normalize(l_dir + jitter);
        let origin = hit_p + n * 1e-3;
        if (!any_hit(origin, l, 1e4, count)) {
            shadow += 1.0;
        }
    }
    shadow /= f32(n_samp);
    let h = normalize(v + l_dir);
    let nol = max(dot(n, l_dir), 0.0);
    let noh = max(dot(n, h), 0.0);
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = max(noh * noh * (a2 - 1.0) + 1.0, 1e-4);
    let d = a2 / (3.14159265 * denom * denom);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let f = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - clamp(dot(v, h), 0.0, 1.0), 5.0);
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
    let diffuse = kd * albedo / 3.14159265;
    let spec = f * d * 0.25;
    return (diffuse + spec) * l_col * nol * shadow + albedo * 0.04;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let width = u32(u.cam.x);
    let height = u32(u.cam.y);
    if (gid.x >= width || gid.y >= height) { return; }

    let count = u.params.x;
    let samples = max(u.params.y, 1u);
    let do_bounce = u.params.z != 0u;
    var state = u.params.w ^ hash(gid.x * 1973u ^ gid.y * 9277u ^ u.params.w * 26699u);

    let eye = u.eye.xyz;
    let look = u.look_at.xyz;
    let up = u.up.xyz;
    let forward = normalize(look - eye);
    let right = normalize(cross(forward, up));
    let cam_up = normalize(cross(right, forward));
    let aspect = u.cam.x / max(u.cam.y, 1.0);
    let half_h = tan(u.cam.z * 0.5);
    let half_w = half_h * aspect;
    let uu = (2.0 * (f32(gid.x) + 0.5) / u.cam.x) - 1.0;
    let vv = 1.0 - (2.0 * (f32(gid.y) + 0.5) / u.cam.y);
    let dir = normalize(forward + right * (uu * half_w) + cam_up * (vv * half_h));

    var acc = vec3<f32>(0.0);
    for (var s = 0u; s < samples; s++) {
        let hit = closest(eye, dir, count);
        if (hit.x < 0.0) {
            acc += vec3<f32>(0.06, 0.07, 0.09);
            continue;
        }
        let n = hit.yzw;
        let hit_p = eye + dir * hit.x;
        // recover material from nearest box (re-intersect for index)
        var albedo = vec3<f32>(0.7);
        var metallic = 0.0;
        var roughness = 0.5;
        var best_t = 1e9;
        for (var i = 0u; i < count; i++) {
            let h2 = intersect_obb(eye, dir, boxes[i]);
            if (h2.x > 1e-4 && h2.x < best_t) {
                best_t = h2.x;
                albedo = boxes[i].albedo;
                metallic = boxes[i].metallic;
                roughness = boxes[i].roughness;
            }
        }
        var col = shade(n, -dir, albedo, metallic, roughness, hit_p, count,
            select(1u, samples, !do_bounce), &state);
        if (do_bounce) {
            let r1 = rand(&state);
            let r2 = rand(&state);
            let phi = 6.2831853 * r1;
            let rr = sqrt(r2);
            let local = vec3<f32>(cos(phi) * rr, sqrt(max(1.0 - r2, 0.0)), sin(phi) * rr);
            var tvec = cross(n, vec3<f32>(0.0, 1.0, 0.0));
            if (length(tvec) < 1e-4) {
                tvec = cross(n, vec3<f32>(1.0, 0.0, 0.0));
            }
            tvec = normalize(tvec);
            let bvec = cross(tvec, n);
            let bounce_dir = normalize(tvec * local.x + n * local.y + bvec * local.z);
            let b_origin = hit_p + n * 1e-3;
            let h2 = closest(b_origin, bounce_dir, count);
            if (h2.x > 0.0) {
                var a2 = vec3<f32>(0.7);
                var m2 = 0.0;
                var rgh = 0.5;
                var bt = 1e9;
                for (var i = 0u; i < count; i++) {
                    let hx = intersect_obb(b_origin, bounce_dir, boxes[i]);
                    if (hx.x > 1e-4 && hx.x < bt) {
                        bt = hx.x;
                        a2 = boxes[i].albedo;
                        m2 = boxes[i].metallic;
                        rgh = boxes[i].roughness;
                    }
                }
                let hp2 = b_origin + bounce_dir * h2.x;
                let indirect = shade(h2.yzw, -bounce_dir, a2, m2, rgh, hp2, count, 1u, &state);
                col += indirect * albedo * 0.35;
            }
        }
        acc += col;
    }
    acc /= f32(samples);
    let mapped = acc / (acc + vec3<f32>(1.0));
    textureStore(out_tex, vec2<i32>(i32(gid.x), i32(gid.y)), vec4<f32>(mapped, 1.0));
}
"#;

/// Affine 3×4 row-major for `TlasInstance` from a mesh instance (T · Ry · S).
pub fn instance_affine(i: &MeshInstance) -> [f32; 12] {
    let (s, c) = i.yaw.sin_cos();
    let sc = i.scale;
    [
        sc * c,
        0.0,
        sc * s,
        i.position[0],
        0.0,
        sc,
        0.0,
        i.position[1],
        -sc * s,
        0.0,
        sc * c,
        i.position[2],
    ]
}

/// Position-only unit cube (36 verts) for BLAS — matches PBR cube topology.
pub fn unit_cube_positions() -> Vec<[f32; 3]> {
    crate::pbr::unit_cube()
        .into_iter()
        .map(|v| v.position)
        .collect()
}

/// TraceSeal HW ray-query compute (requires `enable wgpu_ray_query` + TLAS bind).
pub const TRACE_SEAL_HW_WGSL: &str = r#"
enable wgpu_ray_query;

struct RtUniforms {
    eye: vec4<f32>,
    look_at: vec4<f32>,
    up: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    cam: vec4<f32>,
    params: vec4<u32>,
};

struct RtBox {
    center: vec3<f32>,
    half: f32,
    albedo: vec3<f32>,
    yaw: f32,
    metallic: f32,
    roughness: f32,
    pad0: f32,
    pad1: f32,
};

@group(0) @binding(0) var<uniform> u: RtUniforms;
@group(0) @binding(1) var<storage, read> boxes: array<RtBox>;
@group(0) @binding(2) var out_tex: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(3) var acc_struct: acceleration_structure;

fn hash(x: u32) -> u32 {
    var v = x;
    v = v ^ (v >> 16u);
    v = v * 0x7feb352du;
    v = v ^ (v >> 15u);
    v = v * 0x846ca68bu;
    return v ^ (v >> 16u);
}

fn rand(state: ptr<function, u32>) -> f32 {
    *state = hash(*state);
    return f32(*state) * (1.0 / 4294967296.0);
}

fn primary_hit(origin: vec3<f32>, dir: vec3<f32>) -> RayIntersection {
    var rq: ray_query;
    rayQueryInitialize(&rq, acc_struct, RayDesc(0u, 0xFFu, 0.001, 1e5, origin, dir));
    rayQueryProceed(&rq);
    return rayQueryGetCommittedIntersection(&rq);
}

fn occluded(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> bool {
    var rq: ray_query;
    rayQueryInitialize(&rq, acc_struct, RayDesc(0u, 0xFFu, 0.001, t_max, origin, dir));
    rayQueryProceed(&rq);
    let hit = rayQueryGetCommittedIntersection(&rq);
    return hit.kind != RAY_QUERY_INTERSECTION_NONE;
}

fn shade(n: vec3<f32>, v: vec3<f32>, albedo: vec3<f32>, metallic: f32, roughness: f32,
         hit_p: vec3<f32>, soft: u32, state: ptr<function, u32>) -> vec3<f32> {
    let l_dir = normalize(u.light_dir.xyz);
    let l_col = u.light_color.xyz * u.light_dir.w;
    var shadow = 0.0;
    let n_samp = max(soft, 1u);
    for (var s = 0u; s < n_samp; s++) {
        let jitter = vec3<f32>(rand(state) - 0.5, rand(state) - 0.5, rand(state) - 0.5) * 0.05;
        let l = normalize(l_dir + jitter);
        let origin = hit_p + n * 1e-3;
        if (!occluded(origin, l, 1e4)) {
            shadow += 1.0;
        }
    }
    shadow /= f32(n_samp);
    let h = normalize(v + l_dir);
    let nol = max(dot(n, l_dir), 0.0);
    let noh = max(dot(n, h), 0.0);
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = max(noh * noh * (a2 - 1.0) + 1.0, 1e-4);
    let d = a2 / (3.14159265 * denom * denom);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let f = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - clamp(dot(v, h), 0.0, 1.0), 5.0);
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
    let diffuse = kd * albedo / 3.14159265;
    let spec = f * d * 0.25;
    return (diffuse + spec) * l_col * nol * shadow + albedo * 0.04;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let width = u32(u.cam.x);
    let height = u32(u.cam.y);
    if (gid.x >= width || gid.y >= height) { return; }

    let samples = max(u.params.y, 1u);
    let do_bounce = u.params.z != 0u;
    var state = u.params.w ^ hash(gid.x * 1973u ^ gid.y * 9277u ^ u.params.w * 26699u);

    let eye = u.eye.xyz;
    let look = u.look_at.xyz;
    let upv = u.up.xyz;
    let forward = normalize(look - eye);
    let right = normalize(cross(forward, upv));
    let cam_up = normalize(cross(right, forward));
    let aspect = u.cam.x / max(u.cam.y, 1.0);
    let half_h = tan(u.cam.z * 0.5);
    let half_w = half_h * aspect;
    let uu = (2.0 * (f32(gid.x) + 0.5) / u.cam.x) - 1.0;
    let vv = 1.0 - (2.0 * (f32(gid.y) + 0.5) / u.cam.y);
    let dir = normalize(forward + right * (uu * half_w) + cam_up * (vv * half_h));

    var acc = vec3<f32>(0.0);
    for (var s = 0u; s < samples; s++) {
        let hit = primary_hit(eye, dir);
        if (hit.kind == RAY_QUERY_INTERSECTION_NONE) {
            acc += vec3<f32>(0.06, 0.07, 0.09);
            continue;
        }
        let idx = hit.instance_custom_data;
        var albedo = vec3<f32>(0.7);
        var metallic = 0.0;
        var roughness = 0.5;
        var center = vec3<f32>(0.0);
        if (idx < u.params.x) {
            albedo = boxes[idx].albedo;
            metallic = boxes[idx].metallic;
            roughness = boxes[idx].roughness;
            center = boxes[idx].center;
        }
        let hit_p = eye + dir * hit.t;
        // Cube-ish geometric normal from center → hit (agent-stable, no vertex return).
        var n_stable = normalize(hit_p - center);
        if (dot(n_stable, -dir) < 0.0) {
            n_stable = -n_stable;
        }
        var col = shade(n_stable, -dir, albedo, metallic, roughness, hit_p,
            select(1u, samples, !do_bounce), &state);
        if (do_bounce) {
            let r1 = rand(&state);
            let r2 = rand(&state);
            let phi = 6.2831853 * r1;
            let rr = sqrt(r2);
            let local = vec3<f32>(cos(phi) * rr, sqrt(max(1.0 - r2, 0.0)), sin(phi) * rr);
            var tvec = cross(n_stable, vec3<f32>(0.0, 1.0, 0.0));
            if (length(tvec) < 1e-4) {
                tvec = cross(n_stable, vec3<f32>(1.0, 0.0, 0.0));
            }
            tvec = normalize(tvec);
            let bvec = cross(tvec, n_stable);
            let bounce_dir = normalize(tvec * local.x + n_stable * local.y + bvec * local.z);
            let b_origin = hit_p + n_stable * 1e-3;
            let h2 = primary_hit(b_origin, bounce_dir);
            if (h2.kind != RAY_QUERY_INTERSECTION_NONE) {
                let idx2 = h2.instance_custom_data;
                var a2 = vec3<f32>(0.7);
                var m2 = 0.0;
                var rgh = 0.5;
                var c2 = vec3<f32>(0.0);
                if (idx2 < u.params.x) {
                    a2 = boxes[idx2].albedo;
                    m2 = boxes[idx2].metallic;
                    rgh = boxes[idx2].roughness;
                    c2 = boxes[idx2].center;
                }
                let hp2 = b_origin + bounce_dir * h2.t;
                var n2 = normalize(hp2 - c2);
                if (dot(n2, -bounce_dir) < 0.0) { n2 = -n2; }
                let indirect = shade(n2, -bounce_dir, a2, m2, rgh, hp2, 1u, &state);
                col += indirect * albedo * 0.35;
            }
        }
        acc += col;
    }
    acc /= f32(samples);
    let mapped = acc / (acc + vec3<f32>(1.0));
    textureStore(out_tex, vec2<i32>(i32(gid.x), i32(gid.y)), vec4<f32>(mapped, 1.0));
}
"#;
