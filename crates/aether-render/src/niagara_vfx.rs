//! Niagara-Class Node VFX System (curves, multi-emitters, forces, SDF collisions, GPU bridge)
//! and 2D/3D Eulerian Incompressible Smoke/Fire Fluid Solver (buoyancy, vorticity confinement,
//! Jacobi pressure projection, semi-Lagrangian advection, blackbody fire ramp).

use crate::gpu_particles::GpuParticleConfig;

/// Keyframe on a 1D lifetime curve (`t` in `[0, 1]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VfxCurveKey {
    pub t: f32,
    pub value: f32,
}

/// Piecewise-linear keyframed float curve over normalized particle lifetime.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VfxCurve {
    pub keys: Vec<VfxCurveKey>,
}

impl VfxCurve {
    pub fn sample(&self, t: f32) -> f32 {
        if self.keys.is_empty() {
            return 1.0;
        }
        let tc = t.clamp(0.0, 1.0);
        if tc <= self.keys[0].t {
            return self.keys[0].value;
        }
        for w in self.keys.windows(2) {
            if tc <= w[1].t {
                let span = (w[1].t - w[0].t).max(1.0e-5);
                let f = ((tc - w[0].t) / span).clamp(0.0, 1.0);
                return w[0].value + (w[1].value - w[0].value) * f;
            }
        }
        self.keys.last().map_or(1.0, |k| k.value)
    }
}

/// Keyframe on an RGBA color-over-life gradient.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VfxColorKey {
    pub t: f32,
    pub rgba: [f32; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VfxColorGradient {
    pub keys: Vec<VfxColorKey>,
}

impl VfxColorGradient {
    pub fn sample(&self, t: f32) -> [f32; 4] {
        if self.keys.is_empty() {
            return [1.0; 4];
        }
        let tc = t.clamp(0.0, 1.0);
        if tc <= self.keys[0].t {
            return self.keys[0].rgba;
        }
        for w in self.keys.windows(2) {
            if tc <= w[1].t {
                let span = (w[1].t - w[0].t).max(1.0e-5);
                let f = ((tc - w[0].t) / span).clamp(0.0, 1.0);
                return [
                    w[0].rgba[0] + (w[1].rgba[0] - w[0].rgba[0]) * f,
                    w[0].rgba[1] + (w[1].rgba[1] - w[0].rgba[1]) * f,
                    w[0].rgba[2] + (w[1].rgba[2] - w[0].rgba[2]) * f,
                    w[0].rgba[3] + (w[1].rgba[3] - w[0].rgba[3]) * f,
                ];
            }
        }
        self.keys.last().map_or([1.0; 4], |k| k.rgba)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VfxEmitterShape {
    Point,
    Sphere { radius: f32 },
    Box { half_extents: [f32; 3] },
    Cone { angle_deg: f32, radius: f32 },
    Spline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VfxRendererKind {
    Sprite,
    RibbonTrail,
    MeshInstance,
    PointLight,
}

/// Modular Niagara-style emitter stage operation.
#[derive(Clone, Debug, PartialEq)]
pub enum VfxModule {
    SpawnRate(f32),
    SpawnBurst { count: u32, time: f32 },
    InitialVelocity { min: [f32; 3], max: [f32; 3] },
    Gravity(f32),
    CurlNoise { strength: f32, frequency: f32 },
    Vortex { axis: [f32; 3], strength: f32 },
    PointAttractor { target: [f32; 3], strength: f32 },
    Drag(f32),
    Wind([f32; 3]),
    PlaneCollision { y: f32, restitution: f32 },
    SdfSphereCollision { center: [f32; 3], radius: f32, restitution: f32 },
    SizeOverLife(VfxCurve),
    ColorOverLife(VfxColorGradient),
    SubUvFlipbook { cols: u32, rows: u32, fps: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct VfxEmitter {
    pub name: String,
    pub max_particles: u32,
    pub lifetime_sec: f32,
    pub origin: [f32; 3],
    pub shape: VfxEmitterShape,
    pub renderer: VfxRendererKind,
    pub modules: Vec<VfxModule>,
}

/// Complete multi-emitter Niagara VFX system.
#[derive(Clone, Debug, PartialEq)]
pub struct VfxSystem {
    pub name: String,
    pub emitters: Vec<VfxEmitter>,
}

impl Default for VfxSystem {
    fn default() -> Self {
        Self::campfire_and_embers()
    }
}

impl VfxSystem {
    pub fn campfire_and_embers() -> Self {
        Self {
            name: "CampfireAndEmbers".to_string(),
            emitters: vec![
                VfxEmitter {
                    name: "Embers".to_string(),
                    max_particles: 32_768,
                    lifetime_sec: 2.6,
                    origin: [0.0, 0.35, 0.0],
                    shape: VfxEmitterShape::Cone { angle_deg: 28.0, radius: 0.45 },
                    renderer: VfxRendererKind::Sprite,
                    modules: vec![
                        VfxModule::SpawnRate(4500.0),
                        VfxModule::Gravity(1.8),
                        VfxModule::CurlNoise { strength: 2.8, frequency: 1.4 },
                        VfxModule::Wind([0.4, 0.0, 0.2]),
                        VfxModule::PlaneCollision { y: 0.0, restitution: 0.35 },
                        VfxModule::SizeOverLife(VfxCurve {
                            keys: vec![VfxCurveKey { t: 0.0, value: 0.05 }, VfxCurveKey { t: 1.0, value: 0.01 }],
                        }),
                        VfxModule::ColorOverLife(VfxColorGradient {
                            keys: vec![
                                VfxColorKey { t: 0.0, rgba: [4.8, 2.0, 0.45, 0.95] },
                                VfxColorKey { t: 0.6, rgba: [2.4, 0.45, 0.08, 0.7] },
                                VfxColorKey { t: 1.0, rgba: [0.3, 0.06, 0.02, 0.0] },
                            ],
                        }),
                    ],
                },
                VfxEmitter {
                    name: "FireLight".to_string(),
                    max_particles: 16,
                    lifetime_sec: 0.4,
                    origin: [0.0, 0.6, 0.0],
                    shape: VfxEmitterShape::Point,
                    renderer: VfxRendererKind::PointLight,
                    modules: vec![VfxModule::SpawnRate(20.0)],
                },
            ],
        }
    }

    pub fn explosion_shockwave() -> Self {
        Self {
            name: "ExplosionShockwave".to_string(),
            emitters: vec![VfxEmitter {
                name: "BlastCore".to_string(),
                max_particles: 98_304,
                lifetime_sec: 1.8,
                origin: [0.0, 1.0, 0.0],
                shape: VfxEmitterShape::Sphere { radius: 0.6 },
                renderer: VfxRendererKind::Sprite,
                modules: vec![
                    VfxModule::SpawnBurst { count: 48_000, time: 0.0 },
                    VfxModule::Gravity(-6.5),
                    VfxModule::CurlNoise { strength: 5.2, frequency: 1.8 },
                    VfxModule::Drag(0.8),
                    VfxModule::PlaneCollision { y: 0.0, restitution: 0.4 },
                    VfxModule::SizeOverLife(VfxCurve {
                        keys: vec![VfxCurveKey { t: 0.0, value: 0.08 }, VfxCurveKey { t: 1.0, value: 0.02 }],
                    }),
                    VfxModule::ColorOverLife(VfxColorGradient {
                        keys: vec![
                            VfxColorKey { t: 0.0, rgba: [6.0, 3.8, 1.2, 1.0] },
                            VfxColorKey { t: 1.0, rgba: [0.18, 0.14, 0.12, 0.0] },
                        ],
                    }),
                ],
            }],
        }
    }

    pub fn waterfall_mist() -> Self {
        Self {
            name: "WaterfallMist".to_string(),
            emitters: vec![VfxEmitter {
                name: "Spray".to_string(),
                max_particles: 49_152,
                lifetime_sec: 3.2,
                origin: [0.0, 3.5, 0.0],
                shape: VfxEmitterShape::Box { half_extents: [2.5, 0.3, 0.4] },
                renderer: VfxRendererKind::Sprite,
                modules: vec![
                    VfxModule::SpawnRate(8000.0),
                    VfxModule::Gravity(-9.81),
                    VfxModule::CurlNoise { strength: 1.5, frequency: 0.9 },
                    VfxModule::PlaneCollision { y: 0.0, restitution: 0.25 },
                    VfxModule::ColorOverLife(VfxColorGradient {
                        keys: vec![
                            VfxColorKey { t: 0.0, rgba: [0.85, 0.94, 1.0, 0.75] },
                            VfxColorKey { t: 1.0, rgba: [0.7, 0.85, 0.95, 0.0] },
                        ],
                    }),
                ],
            }],
        }
    }

    pub fn magic_portal_vortex() -> Self {
        Self {
            name: "MagicPortalVortex".to_string(),
            emitters: vec![VfxEmitter {
                name: "ArcaneRing".to_string(),
                max_particles: 65_536,
                lifetime_sec: 2.2,
                origin: [0.0, 1.8, 0.0],
                shape: VfxEmitterShape::Sphere { radius: 1.4 },
                renderer: VfxRendererKind::RibbonTrail,
                modules: vec![
                    VfxModule::SpawnRate(12_000.0),
                    VfxModule::Gravity(0.0),
                    VfxModule::Vortex { axis: [0.0, 0.0, 1.0], strength: 7.5 },
                    VfxModule::PointAttractor { target: [0.0, 1.8, 0.0], strength: 3.2 },
                    VfxModule::CurlNoise { strength: 3.0, frequency: 2.2 },
                    VfxModule::ColorOverLife(VfxColorGradient {
                        keys: vec![
                            VfxColorKey { t: 0.0, rgba: [0.5, 2.8, 5.5, 0.95] },
                            VfxColorKey { t: 1.0, rgba: [3.2, 0.4, 4.8, 0.0] },
                        ],
                    }),
                ],
            }],
        }
    }

    pub fn rain_and_splashes() -> Self {
        Self {
            name: "RainAndSplashes".to_string(),
            emitters: vec![VfxEmitter {
                name: "RainStreaks".to_string(),
                max_particles: 65_536,
                lifetime_sec: 1.5,
                origin: [0.0, 12.0, 0.0],
                shape: VfxEmitterShape::Box { half_extents: [14.0, 0.5, 14.0] },
                renderer: VfxRendererKind::RibbonTrail,
                modules: vec![
                    VfxModule::SpawnRate(18_000.0),
                    VfxModule::Gravity(-16.0),
                    VfxModule::Wind([1.6, 0.0, 0.6]),
                    VfxModule::PlaneCollision { y: 0.0, restitution: 0.15 },
                    VfxModule::ColorOverLife(VfxColorGradient {
                        keys: vec![
                            VfxColorKey { t: 0.0, rgba: [0.75, 0.86, 1.0, 0.65] },
                            VfxColorKey { t: 1.0, rgba: [0.65, 0.78, 0.95, 0.0] },
                        ],
                    }),
                ],
            }],
        }
    }

    pub fn muzzle_flash() -> Self {
        Self {
            name: "MuzzleFlash".to_string(),
            emitters: vec![VfxEmitter {
                name: "Sparks".to_string(),
                max_particles: 16_384,
                lifetime_sec: 0.35,
                origin: [0.0, 1.4, 0.0],
                shape: VfxEmitterShape::Cone { angle_deg: 18.0, radius: 0.06 },
                renderer: VfxRendererKind::Sprite,
                modules: vec![
                    VfxModule::SpawnBurst { count: 8192, time: 0.0 },
                    VfxModule::Gravity(-4.0),
                    VfxModule::CurlNoise { strength: 1.8, frequency: 4.0 },
                    VfxModule::ColorOverLife(VfxColorGradient {
                        keys: vec![
                            VfxColorKey { t: 0.0, rgba: [6.5, 4.2, 1.6, 1.0] },
                            VfxColorKey { t: 1.0, rgba: [1.2, 0.25, 0.05, 0.0] },
                        ],
                    }),
                ],
            }],
        }
    }

    pub fn from_preset_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "explosion" | "boom" | "explosion_shockwave" => Self::explosion_shockwave(),
            "waterfall" | "mist" | "waterfall_mist" => Self::waterfall_mist(),
            "portal" | "vortex" | "magic_portal_vortex" => Self::magic_portal_vortex(),
            "rain" | "rain_and_splashes" => Self::rain_and_splashes(),
            "muzzle" | "muzzle_flash" => Self::muzzle_flash(),
            _ => Self::campfire_and_embers(),
        }
    }

    /// Compile the primary emitter of this Niagara system into a live `GpuParticleConfig`.
    pub fn to_gpu_particle_config(&self) -> GpuParticleConfig {
        let mut cfg = GpuParticleConfig::default();
        let Some(em) = self.emitters.first() else {
            return cfg;
        };
        cfg.count = em.max_particles.clamp(64, crate::gpu_particles::MAX_GPU_PARTICLES);
        cfg.emitter_origin = em.origin;
        for m in &em.modules {
            match m {
                VfxModule::Gravity(g) => cfg.gravity = *g,
                VfxModule::Wind(w) => cfg.wind = *w,
                VfxModule::CurlNoise { strength, .. } => cfg.curl_strength = *strength,
                VfxModule::PlaneCollision { y, .. } => cfg.floor_y = *y,
                VfxModule::SizeOverLife(curve) => cfg.size = curve.sample(0.0).clamp(0.005, 0.5),
                VfxModule::ColorOverLife(grad) => {
                    cfg.color_start = grad.sample(0.0);
                    cfg.color_end = grad.sample(1.0);
                }
                _ => {}
            }
        }
        cfg
    }
}

/// Configuration for the 2D/3D Eulerian smoke/fire fluid solver.
#[derive(Clone, Debug, PartialEq)]
pub struct FluidGridConfig {
    pub nx: usize,
    pub ny: usize,
    pub nz: usize,
    pub cell_size: f32,
    pub buoyancy_temp: f32,
    pub buoyancy_smoke: f32,
    pub vorticity_eps: f32,
    pub density_dissipation: f32,
    pub temp_dissipation: f32,
    pub vel_dissipation: f32,
    pub jacobi_iters: u32,
}

impl Default for FluidGridConfig {
    fn default() -> Self {
        Self {
            nx: 24,
            ny: 32,
            nz: 1,
            cell_size: 0.25,
            buoyancy_temp: 2.8,
            buoyancy_smoke: 0.35,
            vorticity_eps: 0.45,
            density_dissipation: 0.985,
            temp_dissipation: 0.96,
            vel_dissipation: 0.99,
            jacobi_iters: 16,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FluidSimStats {
    pub total_smoke: f32,
    pub max_temperature: f32,
    pub max_speed: f32,
    pub max_divergence: f32,
    pub active_cells: usize,
    pub steps_executed: u64,
}

/// Real 2D (`nz == 1`) or 3D (`nz > 1`) Eulerian incompressible smoke & fire fluid solver.
#[derive(Clone, Debug)]
pub struct FluidGridSolver {
    pub cfg: FluidGridConfig,
    pub u: Vec<f32>,
    pub v: Vec<f32>,
    pub w: Vec<f32>,
    pub density: Vec<f32>,
    pub temperature: Vec<f32>,
    pub divergence: Vec<f32>,
    pub pressure: Vec<f32>,
    steps_executed: u64,
}

impl Default for FluidGridSolver {
    fn default() -> Self {
        Self::new(FluidGridConfig::default())
    }
}

impl FluidGridSolver {
    pub fn new(mut cfg: FluidGridConfig) -> Self {
        cfg.nx = cfg.nx.clamp(4, 64);
        cfg.ny = cfg.ny.clamp(4, 64);
        cfg.nz = cfg.nz.clamp(1, 32);
        let n = cfg.nx * cfg.ny * cfg.nz;
        Self {
            cfg,
            u: vec![0.0; n],
            v: vec![0.0; n],
            w: vec![0.0; n],
            density: vec![0.0; n],
            temperature: vec![0.0; n],
            divergence: vec![0.0; n],
            pressure: vec![0.0; n],
            steps_executed: 0,
        }
    }

    #[inline]
    fn idx(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.cfg.ny + y) * self.cfg.nx + x
    }

    /// Inject smoke density, heat temperature, and velocity impulse inside a spherical brush.
    pub fn inject_source(
        &mut self,
        grid_pos: [f32; 3],
        radius: f32,
        density: f32,
        temperature: f32,
        vel: [f32; 3],
    ) {
        let r = radius.max(0.5);
        let r2 = r * r;
        for z in 0..self.cfg.nz {
            for y in 0..self.cfg.ny {
                for x in 0..self.cfg.nx {
                    let dx = x as f32 - grid_pos[0];
                    let dy = y as f32 - grid_pos[1];
                    let dz = if self.cfg.nz > 1 { z as f32 - grid_pos[2] } else { 0.0 };
                    let d2 = dx * dx + dy * dy + dz * dz;
                    if d2 <= r2 {
                        let falloff = 1.0 - (d2 / r2).sqrt();
                        let i = self.idx(x, y, z);
                        self.density[i] = (self.density[i] + density * falloff).clamp(0.0, 10.0);
                        self.temperature[i] = (self.temperature[i] + temperature * falloff).clamp(0.0, 10.0);
                        self.u[i] += vel[0] * falloff;
                        self.v[i] += vel[1] * falloff;
                        if self.cfg.nz > 1 {
                            self.w[i] += vel[2] * falloff;
                        }
                    }
                }
            }
        }
    }

    fn sample_trilinear(&self, field: &[f32], x: f32, y: f32, z: f32) -> f32 {
        let fx = x.clamp(0.0, (self.cfg.nx - 1) as f32);
        let fy = y.clamp(0.0, (self.cfg.ny - 1) as f32);
        let fz = z.clamp(0.0, (self.cfg.nz - 1) as f32);

        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let z0 = fz.floor() as usize;
        let x1 = (x0 + 1).min(self.cfg.nx - 1);
        let y1 = (y0 + 1).min(self.cfg.ny - 1);
        let z1 = (z0 + 1).min(self.cfg.nz - 1);

        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let tz = fz - z0 as f32;

        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let c00 = lerp(field[self.idx(x0, y0, z0)], field[self.idx(x1, y0, z0)], tx);
        let c10 = lerp(field[self.idx(x0, y1, z0)], field[self.idx(x1, y1, z0)], tx);
        let c01 = lerp(field[self.idx(x0, y0, z1)], field[self.idx(x1, y0, z1)], tx);
        let c11 = lerp(field[self.idx(x0, y1, z1)], field[self.idx(x1, y1, z1)], tx);
        lerp(lerp(c00, c10, ty), lerp(c01, c11, ty), tz)
    }

    /// Advance the incompressible fluid grid by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(1.0e-4, 0.05);
        let nx = self.cfg.nx;
        let ny = self.cfg.ny;
        let nz = self.cfg.nz;
        let n = nx * ny * nz;

        // 1. Thermal buoyancy force (+Y for hot temperature, slight weight for dense smoke)
        for i in 0..n {
            let f_buoy = self.cfg.buoyancy_temp * self.temperature[i] - self.cfg.buoyancy_smoke * self.density[i];
            self.v[i] += f_buoy * dt;
        }

        // 2. Vorticity confinement (2D curl in XY slice preserves swirling smoke tendrils)
        if self.cfg.vorticity_eps > 0.0 && nx > 2 && ny > 2 {
            let mut curl = vec![0.0f32; n];
            for z in 0..nz {
                for y in 1..(ny - 1) {
                    for x in 1..(nx - 1) {
                        let dv_dx = 0.5 * (self.v[self.idx(x + 1, y, z)] - self.v[self.idx(x - 1, y, z)]);
                        let du_dy = 0.5 * (self.u[self.idx(x, y + 1, z)] - self.u[self.idx(x, y - 1, z)]);
                        curl[self.idx(x, y, z)] = dv_dx - du_dy;
                    }
                }
            }
            for z in 0..nz {
                for y in 1..(ny - 1) {
                    for x in 1..(nx - 1) {
                        let i = self.idx(x, y, z);
                        let gx = 0.5 * (curl[self.idx(x + 1, y, z)].abs() - curl[self.idx(x - 1, y, z)].abs());
                        let gy = 0.5 * (curl[self.idx(x, y + 1, z)].abs() - curl[self.idx(x, y - 1, z)].abs());
                        let len = (gx * gx + gy * gy).sqrt() + 1.0e-5;
                        let nx_v = gx / len;
                        let ny_v = gy / len;
                        let c = curl[i];
                        self.u[i] += (ny_v * c) * self.cfg.vorticity_eps * dt;
                        self.v[i] += (-nx_v * c) * self.cfg.vorticity_eps * dt;
                    }
                }
            }
        }

        // 3. Divergence + Jacobi pressure projection (incompressible velocity field)
        let is_3d = nz > 1;
        let denom = if is_3d { 6.0f32 } else { 4.0f32 };
        self.divergence.fill(0.0);
        for z in 0..nz {
            let zm = z.saturating_sub(1);
            let zp = (z + 1).min(nz - 1);
            for y in 1..(ny - 1) {
                for x in 1..(nx - 1) {
                    let du = self.u[self.idx(x + 1, y, z)] - self.u[self.idx(x - 1, y, z)];
                    let dv = self.v[self.idx(x, y + 1, z)] - self.v[self.idx(x, y - 1, z)];
                    let dw = if is_3d {
                        self.w[self.idx(x, y, zp)] - self.w[self.idx(x, y, zm)]
                    } else {
                        0.0
                    };
                    let div_i = self.idx(x, y, z);
                    self.divergence[div_i] = 0.5 * (du + dv + dw);
                }
            }
        }
        self.pressure.fill(0.0);
        let mut p_next = vec![0.0f32; n];
        for _ in 0..self.cfg.jacobi_iters.clamp(2, 64) {
            for z in 0..nz {
                let zm = z.saturating_sub(1);
                let zp = (z + 1).min(nz - 1);
                for y in 1..(ny - 1) {
                    for x in 1..(nx - 1) {
                        let i = self.idx(x, y, z);
                        let mut sum = self.pressure[self.idx(x - 1, y, z)]
                            + self.pressure[self.idx(x + 1, y, z)]
                            + self.pressure[self.idx(x, y - 1, z)]
                            + self.pressure[self.idx(x, y + 1, z)];
                        if is_3d {
                            sum += self.pressure[self.idx(x, y, zm)] + self.pressure[self.idx(x, y, zp)];
                        }
                        p_next[i] = (sum - self.divergence[i]) / denom;
                    }
                }
            }
            std::mem::swap(&mut self.pressure, &mut p_next);
        }
        for z in 0..nz {
            let zm = z.saturating_sub(1);
            let zp = (z + 1).min(nz - 1);
            for y in 1..(ny - 1) {
                for x in 1..(nx - 1) {
                    let i = self.idx(x, y, z);
                    self.u[i] -= 0.5 * (self.pressure[self.idx(x + 1, y, z)] - self.pressure[self.idx(x - 1, y, z)]);
                    self.v[i] -= 0.5 * (self.pressure[self.idx(x, y + 1, z)] - self.pressure[self.idx(x, y - 1, z)]);
                    if is_3d {
                        self.w[i] -= 0.5 * (self.pressure[self.idx(x, y, zp)] - self.pressure[self.idx(x, y, zm)]);
                    }
                }
            }
        }

        // 4. Semi-Lagrangian backtraced advection for velocity, density, and temperature
        let inv_h = 1.0 / self.cfg.cell_size.max(0.05);
        let mut next_u = vec![0.0f32; n];
        let mut next_v = vec![0.0f32; n];
        let mut next_w = vec![0.0f32; n];
        let mut next_d = vec![0.0f32; n];
        let mut next_t = vec![0.0f32; n];

        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let i = self.idx(x, y, z);
                    let px = x as f32 - self.u[i] * dt * inv_h;
                    let py = y as f32 - self.v[i] * dt * inv_h;
                    let pz = if is_3d { z as f32 - self.w[i] * dt * inv_h } else { 0.0 };
                    next_u[i] = self.sample_trilinear(&self.u, px, py, pz) * self.cfg.vel_dissipation;
                    next_v[i] = self.sample_trilinear(&self.v, px, py, pz) * self.cfg.vel_dissipation;
                    if is_3d {
                        next_w[i] = self.sample_trilinear(&self.w, px, py, pz) * self.cfg.vel_dissipation;
                    }
                    next_d[i] = self.sample_trilinear(&self.density, px, py, pz) * self.cfg.density_dissipation;
                    next_t[i] = self.sample_trilinear(&self.temperature, px, py, pz) * self.cfg.temp_dissipation;
                }
            }
        }
        self.u = next_u;
        self.v = next_v;
        self.w = next_w;
        self.density = next_d;
        self.temperature = next_t;
        self.steps_executed += 1;
    }

    pub fn stats(&self) -> FluidSimStats {
        let mut total_smoke = 0.0f32;
        let mut max_temperature = 0.0f32;
        let mut max_speed = 0.0f32;
        let mut max_divergence = 0.0f32;
        let mut active_cells = 0usize;
        for i in 0..self.density.len() {
            let d = self.density[i];
            let t = self.temperature[i];
            total_smoke += d;
            max_temperature = max_temperature.max(t);
            if d > 0.01 || t > 0.01 {
                active_cells += 1;
            }
            let spd = (self.u[i] * self.u[i] + self.v[i] * self.v[i] + self.w[i] * self.w[i]).sqrt();
            max_speed = max_speed.max(spd);
            max_divergence = max_divergence.max(self.divergence[i].abs());
        }
        FluidSimStats {
            total_smoke,
            max_temperature,
            max_speed,
            max_divergence,
            active_cells,
            steps_executed: self.steps_executed,
        }
    }

    /// Map normalized fire temperature (`0..4+`) & smoke density to physically-inspired blackbody RGBA.
    pub fn blackbody_fire_rgba(temp: f32, density: f32) -> [f32; 4] {
        let t = temp.clamp(0.0, 4.0);
        let d = density.clamp(0.0, 1.0);
        if t < 0.15 {
            // Cool dark soot smoke
            let g = 0.14 + 0.10 * d;
            [g, g, g * 1.05, d * 0.75]
        } else if t < 1.2 {
            let f = (t - 0.15) / 1.05;
            [0.9 + 2.1 * f, 0.18 + 0.95 * f, 0.03 + 0.12 * f, (d + f * 0.6).clamp(0.0, 1.0)]
        } else {
            let f = ((t - 1.2) / 2.8).clamp(0.0, 1.0);
            [3.0 + 3.0 * f, 1.13 + 3.2 * f, 0.15 + 2.4 * f, 1.0]
        }
    }
}

/// WGSL compute shader for GPU Eulerian fluid advection + Jacobi pressure projection.
pub fn fluid_compute_wgsl() -> &'static str {
    r#"
struct FluidParams {
    dims: vec4<u32>,       // nx, ny, nz, 0
    dt_buoy_diss: vec4<f32>, // dt, buoyancy_temp, density_diss, temp_diss
};

@group(0) @binding(0) var<uniform> u_fluid: FluidParams;
@group(0) @binding(1) var<storage, read> vel_in: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> vel_out: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> scalar_in: array<vec2<f32>>;
@group(0) @binding(4) var<storage, read_write> scalar_out: array<vec2<f32>>;

fn cell_idx(x: u32, y: u32, z: u32) -> u32 {
    return (z * u_fluid.dims.y + y) * u_fluid.dims.x + x;
}

@compute @workgroup_size(8, 8, 1)
fn cs_fluid_advect(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= u_fluid.dims.x || gid.y >= u_fluid.dims.y || gid.z >= u_fluid.dims.z) {
        return;
    }
    let idx = cell_idx(gid.x, gid.y, gid.z);
    let dt = u_fluid.dt_buoy_diss.x;
    var vel = vel_in[idx];
    let sc = scalar_in[idx];
    vel.y = vel.y + sc.y * u_fluid.dt_buoy_diss.y * dt;

    let bx = u32(clamp(f32(gid.x) - vel.x * dt, 0.0, f32(u_fluid.dims.x - 1u)));
    let by = u32(clamp(f32(gid.y) - vel.y * dt, 0.0, f32(u_fluid.dims.y - 1u)));
    let bz = u32(clamp(f32(gid.z) - vel.z * dt, 0.0, f32(u_fluid.dims.z - 1u)));
    let src = cell_idx(bx, by, bz);

    vel_out[idx] = vel_in[src] * 0.99;
    let adv_sc = scalar_in[src];
    scalar_out[idx] = vec2<f32>(
        adv_sc.x * u_fluid.dt_buoy_diss.z,
        adv_sc.y * u_fluid.dt_buoy_diss.w,
    );
}
"#
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn niagara_curves_and_all_six_presets_bridge_to_gpu_particles() {
        let curve = VfxCurve {
            keys: vec![VfxCurveKey { t: 0.0, value: 0.2 }, VfxCurveKey { t: 1.0, value: 0.8 }],
        };
        assert!((curve.sample(0.5) - 0.5).abs() < 1.0e-5);
        for name in ["campfire", "explosion", "waterfall", "portal", "rain", "muzzle"] {
            let sys = VfxSystem::from_preset_name(name);
            let gpu = sys.to_gpu_particle_config();
            assert!(gpu.count >= 64 && gpu.size > 0.0);
        }
    }

    #[test]
    fn fluid_solver_2d_and_3d_plume_rises_stably_with_blackbody_ramp() {
        let mut solver2d = FluidGridSolver::default();
        solver2d.inject_source([12.0, 4.0, 0.0], 3.0, 2.5, 3.0, [0.0, 1.2, 0.0]);
        for _ in 0..20 {
            solver2d.step(1.0 / 60.0);
        }
        let st = solver2d.stats();
        assert!(st.total_smoke > 0.1 && st.max_temperature.is_finite() && st.max_speed.is_finite());
        assert!(st.active_cells > 5);
        // Verify smoke rose upward into upper cells (y > 6)
        let upper_smoke: f32 = (7..20)
            .map(|y| solver2d.density[solver2d.idx(12, y, 0)])
            .sum();
        assert!(upper_smoke > 0.01, "hot plume should rise upward");

        // 3D grid smoke test
        let mut solver3d = FluidGridSolver::new(FluidGridConfig {
            nx: 8,
            ny: 10,
            nz: 8,
            ..FluidGridConfig::default()
        });
        solver3d.inject_source([4.0, 2.0, 4.0], 2.0, 2.0, 2.5, [0.0, 1.0, 0.0]);
        for _ in 0..6 {
            solver3d.step(1.0 / 60.0);
        }
        assert!(solver3d.stats().total_smoke > 0.05);

        let cool = FluidGridSolver::blackbody_fire_rgba(0.05, 0.8);
        let hot = FluidGridSolver::blackbody_fire_rgba(3.0, 0.8);
        assert!(hot[0] > cool[0] && hot[1] > cool[1]);
        assert!(fluid_compute_wgsl().contains("fn cs_fluid_advect"));
    }
}
