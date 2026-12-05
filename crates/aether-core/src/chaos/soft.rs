//! Soft bodies: tetrahedral XPBD volumes.
//!
//! Method (stated plainly): the body is a tetrahedral mesh of particles. Each substep solves
//! (1) edge-length constraints, (2) one volume constraint per tetrahedron (resists
//! compression and shear of the volume), and optionally (3) a single global pressure
//! constraint over the boundary surface that drives the enclosed volume toward
//! `pressure * rest volume` (inflated balloons, squishy cushions). It is *not* shape matching
//! and not a finite-element solve: stiffness is expressed as XPBD compliance, with small
//! steps and one iteration per substep. Plasticity and fracture are not modelled.

use super::fields::FieldSample;
use super::pool::StateHasher;
use super::worldcol::{self, WorldCol};
use crate::physics_parry::ParryBody;
use glam::Vec3;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SoftConfig {
    pub substeps: u32,
    pub edge_compliance: f32,
    pub volume_compliance: f32,
    /// Target enclosed volume as a multiple of rest volume (1 = none, >1 inflates).
    pub pressure: f32,
    pub pressure_compliance: f32,
    pub damping: f32,
    pub thickness: f32,
    pub friction: f32,
    pub gravity_scale: f32,
}

impl Default for SoftConfig {
    fn default() -> Self {
        Self {
            substeps: 10,
            edge_compliance: 1.0e-5,
            volume_compliance: 1.0e-6,
            pressure: 1.0,
            pressure_compliance: 1.0e-5,
            damping: 0.6,
            thickness: 0.01,
            friction: 0.5,
            gravity_scale: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SoftStats {
    pub particles: u32,
    pub tets: u32,
    pub volume: f32,
    pub rest_volume: f32,
    pub min_tet_ratio: f32,
    pub contacts: u32,
    pub max_speed: f32,
}

pub struct SoftBody {
    pub cfg: SoftConfig,
    pos: Vec<Vec3>,
    prev: Vec<Vec3>,
    vel: Vec<Vec3>,
    inv_mass: Vec<f32>,
    tets: Vec<[u32; 4]>,
    tet_rest: Vec<f32>,
    edges: Vec<(u32, u32, f32)>,
    surface: Vec<[u32; 3]>,
    rest_volume: f32,
    rest_surface_volume: f32,
    accel: Vec<Vec3>,
    cols: Vec<WorldCol>,
    grad: Vec<Vec3>,
    stats: SoftStats,
}

fn tet_volume(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> f32 {
    (b - a).cross(c - a).dot(d - a) / 6.0
}

impl SoftBody {
    /// Tetrahedralised box: `div` cells per axis, six tets per cell.
    pub fn lattice_box(center: Vec3, half: Vec3, div: [usize; 3], density: f32, cfg: SoftConfig) -> Result<Self, String> {
        if div.iter().any(|d| *d == 0 || *d > 40) {
            return Err("lattice divisions must be 1..=40".into());
        }
        if !(half.is_finite() && half.min_element() > 1.0e-3 && density.is_finite() && density > 0.0) {
            return Err("half extents and density must be positive and finite".into());
        }
        let (nx, ny, nz) = (div[0] + 1, div[1] + 1, div[2] + 1);
        let mut pos = Vec::with_capacity(nx * ny * nz);
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let t = Vec3::new(
                        x as f32 / div[0] as f32,
                        y as f32 / div[1] as f32,
                        z as f32 / div[2] as f32,
                    );
                    pos.push(center - half + t * (half * 2.0));
                }
            }
        }
        let id = |x: usize, y: usize, z: usize| (x + nx * (y + ny * z)) as u32;
        let mut tets = Vec::new();
        for z in 0..div[2] {
            for y in 0..div[1] {
                for x in 0..div[0] {
                    let c = [
                        id(x, y, z),
                        id(x + 1, y, z),
                        id(x + 1, y + 1, z),
                        id(x, y + 1, z),
                        id(x, y, z + 1),
                        id(x + 1, y, z + 1),
                        id(x + 1, y + 1, z + 1),
                        id(x, y + 1, z + 1),
                    ];
                    // Kuhn subdivision around the 0-6 diagonal.
                    for t in [
                        [0, 1, 2, 6],
                        [0, 2, 3, 6],
                        [0, 3, 7, 6],
                        [0, 7, 4, 6],
                        [0, 4, 5, 6],
                        [0, 5, 1, 6],
                    ] {
                        tets.push([c[t[0]], c[t[1]], c[t[2]], c[t[3]]]);
                    }
                }
            }
        }
        Self::from_tets(&pos, &tets, density, cfg)
    }

    pub fn from_tets(positions: &[Vec3], tets: &[[u32; 4]], density: f32, cfg: SoftConfig) -> Result<Self, String> {
        let n = positions.len();
        if n < 4 || tets.is_empty() {
            return Err("soft body needs at least one tetrahedron".into());
        }
        if positions.iter().any(|p| !p.is_finite()) {
            return Err("positions must be finite".into());
        }
        let mut tets_ok: Vec<[u32; 4]> = Vec::with_capacity(tets.len());
        let mut rest = Vec::with_capacity(tets.len());
        let mut mass = vec![0.0f32; n];
        for t in tets {
            if t.iter().any(|i| *i as usize >= n) {
                return Err("tet index out of range".into());
            }
            let mut tt = *t;
            let mut v = tet_volume(positions[tt[0] as usize], positions[tt[1] as usize], positions[tt[2] as usize], positions[tt[3] as usize]);
            if v < 0.0 {
                tt.swap(2, 3);
                v = -v;
            }
            if v < 1.0e-12 {
                continue;
            }
            for i in tt {
                mass[i as usize] += v * density * 0.25;
            }
            tets_ok.push(tt);
            rest.push(v);
        }
        if tets_ok.is_empty() {
            return Err("all tetrahedra are degenerate".into());
        }
        // Edges and boundary faces.
        let mut edge_set = std::collections::BTreeSet::new();
        let mut face_count: std::collections::BTreeMap<[u32; 3], (u32, [u32; 3])> = std::collections::BTreeMap::new();
        for t in &tets_ok {
            for (a, b) in [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)] {
                edge_set.insert((t[a].min(t[b]), t[a].max(t[b])));
            }
            // Faces oriented outward for a positively oriented tet.
            for f in [[0, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2]] {
                let tri = [t[f[0]], t[f[1]], t[f[2]]];
                let mut key = tri;
                key.sort_unstable();
                let e = face_count.entry(key).or_insert((0, tri));
                e.0 += 1;
            }
        }
        let edges: Vec<(u32, u32, f32)> = edge_set
            .into_iter()
            .map(|(a, b)| (a, b, positions[a as usize].distance(positions[b as usize])))
            .collect();
        let surface: Vec<[u32; 3]> = face_count.into_values().filter(|(c, _)| *c == 1).map(|(_, t)| t).collect();
        let inv_mass: Vec<f32> = mass.iter().map(|m| if *m > 0.0 { 1.0 / m } else { 0.0 }).collect();
        let rest_volume: f32 = rest.iter().sum();
        let mut sv = 0.0;
        for t in &surface {
            let (a, b, c) = (positions[t[0] as usize], positions[t[1] as usize], positions[t[2] as usize]);
            sv += a.dot(b.cross(c)) / 6.0;
        }
        Ok(Self {
            cfg,
            prev: positions.to_vec(),
            pos: positions.to_vec(),
            vel: vec![Vec3::ZERO; n],
            inv_mass,
            tets: tets_ok,
            tet_rest: rest,
            edges,
            surface,
            rest_volume,
            rest_surface_volume: sv,
            accel: vec![Vec3::ZERO; n],
            cols: Vec::with_capacity(32),
            grad: vec![Vec3::ZERO; n],
            stats: SoftStats::default(),
        })
    }

    pub fn positions(&self) -> &[Vec3] {
        &self.pos
    }

    pub fn velocities(&self) -> &[Vec3] {
        &self.vel
    }

    pub fn surface_triangles(&self) -> &[[u32; 3]] {
        &self.surface
    }

    pub fn tetrahedra(&self) -> &[[u32; 4]] {
        &self.tets
    }

    pub fn stats(&self) -> SoftStats {
        self.stats
    }

    pub fn center_of_mass(&self) -> Vec3 {
        let mut c = Vec3::ZERO;
        let mut m = 0.0;
        for i in 0..self.pos.len() {
            if self.inv_mass[i] > 0.0 {
                let w = 1.0 / self.inv_mass[i];
                c += self.pos[i] * w;
                m += w;
            }
        }
        c / m.max(1.0e-9)
    }

    pub fn set_velocity_all(&mut self, v: Vec3) {
        for x in self.vel.iter_mut() {
            *x = v;
        }
    }

    pub fn pin(&mut self, particle: usize) {
        if particle < self.pos.len() {
            self.inv_mass[particle] = 0.0;
        }
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.u32(self.pos.len() as u32);
        for i in 0..self.pos.len() {
            h.vec3(self.pos[i]);
            h.vec3(self.vel[i]);
        }
    }

    pub fn volume(&self) -> f32 {
        self.tets
            .iter()
            .map(|t| tet_volume(self.pos[t[0] as usize], self.pos[t[1] as usize], self.pos[t[2] as usize], self.pos[t[3] as usize]))
            .sum()
    }

    pub fn step(&mut self, dt: f32, gravity: Vec3, world: &[ParryBody], fields: &dyn Fn(Vec3) -> FieldSample) {
        if !(dt.is_finite() && dt > 0.0) {
            return;
        }
        let cfg = self.cfg;
        let sub = cfg.substeps.clamp(1, 64);
        let h = dt / sub as f32;
        let n = self.pos.len();
        for i in 0..n {
            let s = fields(self.pos[i]);
            self.accel[i] = s.accel + s.delta_v / dt + (s.wind - self.vel[i]) * (if s.wind != Vec3::ZERO { 0.3 } else { 0.0 });
        }
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for p in &self.pos {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        worldcol::gather(world, lo, hi, cfg.thickness + 0.5, &mut self.cols);
        let g = gravity * cfg.gravity_scale;
        let mut contacts = 0u32;
        let inv_h2 = 1.0 / (h * h);
        for _ in 0..sub {
            for i in 0..n {
                self.prev[i] = self.pos[i];
                if self.inv_mass[i] > 0.0 {
                    self.vel[i] += (g + self.accel[i]) * h;
                    self.pos[i] += self.vel[i] * h;
                }
            }
            // Edges.
            let alpha_e = cfg.edge_compliance * inv_h2;
            for k in 0..self.edges.len() {
                let (a, b, rest) = self.edges[k];
                let (a, b) = (a as usize, b as usize);
                let w = self.inv_mass[a] + self.inv_mass[b];
                if w == 0.0 {
                    continue;
                }
                let d = self.pos[a] - self.pos[b];
                let len = d.length();
                if len < 1.0e-9 {
                    continue;
                }
                let lam = -(len - rest) / (w + alpha_e);
                let corr = d / len * lam;
                self.pos[a] += corr * self.inv_mass[a];
                self.pos[b] -= corr * self.inv_mass[b];
            }
            // Tet volumes.
            let alpha_v = cfg.volume_compliance * inv_h2;
            for k in 0..self.tets.len() {
                let t = self.tets[k];
                let p = [
                    self.pos[t[0] as usize],
                    self.pos[t[1] as usize],
                    self.pos[t[2] as usize],
                    self.pos[t[3] as usize],
                ];
                let g0 = (p[3] - p[1]).cross(p[2] - p[1]) / 6.0;
                let g1 = (p[2] - p[0]).cross(p[3] - p[0]) / 6.0;
                let g2 = (p[3] - p[0]).cross(p[1] - p[0]) / 6.0;
                let g3 = (p[1] - p[0]).cross(p[2] - p[0]) / 6.0;
                let gs = [g0, g1, g2, g3];
                let mut denom = alpha_v;
                for q in 0..4 {
                    denom += self.inv_mass[t[q] as usize] * gs[q].length_squared();
                }
                if denom < 1.0e-20 {
                    continue;
                }
                let c = tet_volume(p[0], p[1], p[2], p[3]) - self.tet_rest[k];
                let lam = -c / denom;
                for q in 0..4 {
                    self.pos[t[q] as usize] += gs[q] * (lam * self.inv_mass[t[q] as usize]);
                }
            }
            // Pressure over the boundary.
            if (cfg.pressure - 1.0).abs() > 1.0e-4 && !self.surface.is_empty() {
                self.solve_pressure(inv_h2);
            }
            // World collision.
            for i in 0..n {
                if self.inv_mass[i] == 0.0 {
                    continue;
                }
                let mut p = self.pos[i];
                let prev = self.prev[i];
                for c in &self.cols {
                    if let Some((nrm, depth)) = worldcol::contact(c, world, p, cfg.thickness) {
                        p += nrm * depth;
                        p = worldcol::friction(p, prev, nrm, depth, cfg.friction);
                        contacts += 1;
                    }
                }
                self.pos[i] = p;
            }
            for i in 0..n {
                if self.inv_mass[i] == 0.0 {
                    continue;
                }
                let mut v = (self.pos[i] - self.prev[i]) / h;
                v *= (1.0 - cfg.damping * h).max(0.0);
                if v.length() > 60.0 {
                    v *= 60.0 / v.length();
                }
                self.vel[i] = v;
            }
        }
        self.refresh(contacts);
    }

    fn solve_pressure(&mut self, inv_h2: f32) {
        for g in self.grad.iter_mut() {
            *g = Vec3::ZERO;
        }
        let mut vol = 0.0;
        for t in &self.surface {
            let (a, b, c) = (self.pos[t[0] as usize], self.pos[t[1] as usize], self.pos[t[2] as usize]);
            vol += a.dot(b.cross(c)) / 6.0;
            self.grad[t[0] as usize] += b.cross(c) / 6.0;
            self.grad[t[1] as usize] += c.cross(a) / 6.0;
            self.grad[t[2] as usize] += a.cross(b) / 6.0;
        }
        let target = self.rest_surface_volume * self.cfg.pressure;
        let mut denom = self.cfg.pressure_compliance * inv_h2;
        for i in 0..self.pos.len() {
            denom += self.inv_mass[i] * self.grad[i].length_squared();
        }
        if denom < 1.0e-20 {
            return;
        }
        let lam = -(vol - target) / denom;
        for i in 0..self.pos.len() {
            self.pos[i] += self.grad[i] * (lam * self.inv_mass[i]);
        }
    }

    fn refresh(&mut self, contacts: u32) {
        let mut min_ratio = f32::MAX;
        for (k, t) in self.tets.iter().enumerate() {
            let v = tet_volume(
                self.pos[t[0] as usize],
                self.pos[t[1] as usize],
                self.pos[t[2] as usize],
                self.pos[t[3] as usize],
            );
            min_ratio = min_ratio.min(v / self.tet_rest[k]);
        }
        self.stats = SoftStats {
            particles: self.pos.len() as u32,
            tets: self.tets.len() as u32,
            volume: self.volume(),
            rest_volume: self.rest_volume,
            min_tet_ratio: min_ratio,
            contacts,
            max_speed: self.vel.iter().map(|v| v.length()).fold(0.0, f32::max),
        };
    }
}
