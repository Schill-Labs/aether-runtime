//! Small-step XPBD cloth: stretch / shear / bend constraints, long-range attachments,
//! optional self collision (spatial hash), world collision through parry point projection
//! (plus analytic sphere / capsule / box colliders for character bones), friction, wind and
//! field forces, pins to bones, and tearing.

use super::fields::FieldSample;
use super::pool::StateHasher;
use crate::physics_parry::{ParryBody, ParryColliderKind};
use glam::{Quat, Vec3};

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ClothConfig {
    /// Substeps per fixed step (one constraint iteration per substep: "small steps").
    pub substeps: u32,
    /// Inverse stiffness (m/N). 0 = inextensible.
    pub stretch_compliance: f32,
    pub shear_compliance: f32,
    pub bend_compliance: f32,
    /// Velocity damping per second.
    pub damping: f32,
    /// Collision thickness (particle radius) in metres.
    pub thickness: f32,
    pub friction: f32,
    pub self_collision: bool,
    /// Particles closer than `2 * self_radius` are pushed apart.
    pub self_radius: f32,
    /// A stretch constraint longer than `rest * tear_strain` tears; 0 disables tearing.
    pub tear_strain: f32,
    /// Normal-direction aerodynamic coefficient (acceleration per m/s of relative wind).
    pub wind_drag: f32,
    pub gravity_scale: f32,
    pub use_long_range: bool,
    pub long_range_slack: f32,
    pub max_speed: f32,
}

impl Default for ClothConfig {
    fn default() -> Self {
        Self {
            substeps: 8,
            stretch_compliance: 0.0,
            shear_compliance: 1.0e-6,
            bend_compliance: 2.0e-3,
            damping: 0.4,
            thickness: 0.02,
            friction: 0.4,
            self_collision: false,
            self_radius: 0.02,
            tear_strain: 0.0,
            wind_drag: 1.2,
            gravity_scale: 1.0,
            use_long_range: true,
            long_range_slack: 1.03,
            max_speed: 40.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Stretch,
    Shear,
    Bend,
}

#[derive(Clone, Copy, Debug)]
struct Constraint {
    a: u32,
    b: u32,
    rest: f32,
    kind: Kind,
    alive: bool,
}

#[derive(Clone, Copy, Debug)]
struct Tether {
    particle: u32,
    anchor: u32,
    max_len: f32,
}

/// A particle pinned to a bone / transform: its position follows the bone each step.
#[derive(Clone, Copy, Debug)]
pub struct ClothPin {
    pub particle: u32,
    pub bone: u32,
    /// Offset in the bone's local frame.
    pub local: Vec3,
    target: Vec3,
    prev_target: Vec3,
    saved_inv_mass: f32,
}

/// Analytic collider for dynamic character bodies, updated by the caller each frame.
#[derive(Clone, Copy, Debug)]
pub enum AnalyticCollider {
    Sphere { center: Vec3, radius: f32 },
    Capsule { a: Vec3, b: Vec3, radius: f32 },
    Box { center: Vec3, rot: Quat, half: Vec3 },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ClothStats {
    pub particles: u32,
    pub constraints_alive: u32,
    pub torn: u32,
    pub max_stretch_ratio: f32,
    pub contacts: u32,
    pub self_pairs: u32,
    pub max_speed: f32,
}

enum WorldCol {
    Plane { n: Vec3, off: f32 },
    Shape { body: u32, min: Vec3, max: Vec3 },
}

pub struct Cloth {
    pub cfg: ClothConfig,
    n: usize,
    cols: usize,
    pos: Vec<Vec3>,
    prev: Vec<Vec3>,
    vel: Vec<Vec3>,
    rest_pos: Vec<Vec3>,
    inv_mass: Vec<f32>,
    dead: Vec<bool>,
    tris: Vec<[u32; 3]>,
    tri_edges: Vec<[u32; 3]>,
    cons: Vec<Constraint>,
    tethers: Vec<Tether>,
    pins: Vec<ClothPin>,
    pub analytic: Vec<AnalyticCollider>,
    accel: Vec<Vec3>,
    wind: Vec<Vec3>,
    world_cols: Vec<WorldCol>,
    keys: Vec<(u64, u32)>,
    pairs: Vec<(u32, u32)>,
    stats: ClothStats,
    torn: u32,
}

#[inline]
fn pcv(v: Vec3) -> parry3d::math::Vector {
    parry3d::math::Vector::new(v.x, v.y, v.z)
}

#[inline]
fn from_pv(v: parry3d::math::Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

impl Cloth {
    /// A rectangular sheet: `cols x rows` particles, `spacing` apart, spanning the `u` and
    /// `v` axes from `origin`. Stretch edges, shear diagonals and skip-one bend constraints.
    #[allow(clippy::too_many_arguments)]
    pub fn grid(
        cols: usize,
        rows: usize,
        spacing: f32,
        origin: Vec3,
        u: Vec3,
        v: Vec3,
        mass_per_particle: f32,
        cfg: ClothConfig,
    ) -> Result<Self, String> {
        if cols < 2 || rows < 2 || cols * rows > 250_000 {
            return Err("cloth grid must be between 2x2 and 250k particles".into());
        }
        if !(spacing.is_finite() && spacing > 1.0e-4) || !(mass_per_particle.is_finite() && mass_per_particle > 0.0) {
            return Err("spacing and mass must be positive and finite".into());
        }
        let u = u.normalize_or_zero();
        let v = v.normalize_or_zero();
        if u == Vec3::ZERO || v == Vec3::ZERO || !origin.is_finite() {
            return Err("cloth axes and origin must be finite and non-zero".into());
        }
        let n = cols * rows;
        let mut pos = Vec::with_capacity(n);
        for r in 0..rows {
            for c in 0..cols {
                pos.push(origin + u * (c as f32 * spacing) + v * (r as f32 * spacing));
            }
        }
        let idx = |c: usize, r: usize| (r * cols + c) as u32;
        let mut cons = Vec::with_capacity(n * 6);
        let mut push = |a: u32, b: u32, kind: Kind, pos: &Vec<Vec3>| {
            cons.push(Constraint {
                a,
                b,
                rest: pos[a as usize].distance(pos[b as usize]),
                kind,
                alive: true,
            });
            (cons.len() - 1) as u32
        };
        let mut tris = Vec::with_capacity(n * 2);
        let mut tri_edges = Vec::with_capacity(n * 2);
        let mut hz = vec![u32::MAX; n];
        let mut vt = vec![u32::MAX; n];
        for r in 0..rows {
            for c in 0..cols {
                if c + 1 < cols {
                    hz[r * cols + c] = push(idx(c, r), idx(c + 1, r), Kind::Stretch, &pos);
                }
                if r + 1 < rows {
                    vt[r * cols + c] = push(idx(c, r), idx(c, r + 1), Kind::Stretch, &pos);
                }
            }
        }
        for r in 0..rows - 1 {
            for c in 0..cols - 1 {
                let dg1 = push(idx(c, r), idx(c + 1, r + 1), Kind::Shear, &pos);
                push(idx(c + 1, r), idx(c, r + 1), Kind::Shear, &pos);
                tris.push([idx(c, r), idx(c + 1, r), idx(c + 1, r + 1)]);
                tri_edges.push([hz[r * cols + c], vt[r * cols + c + 1], dg1]);
                tris.push([idx(c, r), idx(c + 1, r + 1), idx(c, r + 1)]);
                tri_edges.push([dg1, hz[(r + 1) * cols + c], vt[r * cols + c]]);
            }
        }
        for r in 0..rows {
            for c in 0..cols {
                if c + 2 < cols {
                    push(idx(c, r), idx(c + 2, r), Kind::Bend, &pos);
                }
                if r + 2 < rows {
                    push(idx(c, r), idx(c, r + 2), Kind::Bend, &pos);
                }
            }
        }
        Ok(Self::assemble(n, cols, pos, tris, tri_edges, cons, 1.0 / mass_per_particle, cfg))
    }

    /// Cloth from an arbitrary triangle mesh: edges are stretch constraints, the vertex pair
    /// opposite each interior edge is a bend constraint.
    pub fn from_mesh(
        positions: &[Vec3],
        triangles: &[[u32; 3]],
        mass_per_particle: f32,
        cfg: ClothConfig,
    ) -> Result<Self, String> {
        let n = positions.len();
        if n < 3 || triangles.is_empty() {
            return Err("mesh needs at least 3 vertices and 1 triangle".into());
        }
        if positions.iter().any(|p| !p.is_finite()) {
            return Err("vertex positions must be finite".into());
        }
        if triangles.iter().any(|t| t.iter().any(|i| *i as usize >= n) || t[0] == t[1] || t[1] == t[2] || t[0] == t[2]) {
            return Err("triangle index out of range or degenerate".into());
        }
        if !(mass_per_particle.is_finite() && mass_per_particle > 0.0) {
            return Err("mass must be positive and finite".into());
        }
        let pos = positions.to_vec();
        let mut cons: Vec<Constraint> = Vec::new();
        let mut edge_map: std::collections::BTreeMap<(u32, u32), (u32, Vec<u32>)> = std::collections::BTreeMap::new();
        let mut tri_edges = Vec::with_capacity(triangles.len());
        for t in triangles {
            let mut te = [0u32; 3];
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let opp = t[(k + 2) % 3];
                let key = (a.min(b), a.max(b));
                let e = edge_map.entry(key).or_insert_with(|| {
                    cons.push(Constraint {
                        a: key.0,
                        b: key.1,
                        rest: pos[key.0 as usize].distance(pos[key.1 as usize]),
                        kind: Kind::Stretch,
                        alive: true,
                    });
                    ((cons.len() - 1) as u32, Vec::new())
                });
                e.1.push(opp);
                te[k] = e.0;
            }
            tri_edges.push(te);
        }
        for (_, opps) in edge_map.values() {
            if opps.len() == 2 && opps[0] != opps[1] {
                cons.push(Constraint {
                    a: opps[0],
                    b: opps[1],
                    rest: pos[opps[0] as usize].distance(pos[opps[1] as usize]),
                    kind: Kind::Bend,
                    alive: true,
                });
            }
        }
        Ok(Self::assemble(n, 0, pos, triangles.to_vec(), tri_edges, cons, 1.0 / mass_per_particle, cfg))
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        n: usize,
        cols: usize,
        pos: Vec<Vec3>,
        tris: Vec<[u32; 3]>,
        tri_edges: Vec<[u32; 3]>,
        cons: Vec<Constraint>,
        inv_m: f32,
        cfg: ClothConfig,
    ) -> Self {
        Self {
            cfg,
            n,
            cols,
            prev: pos.clone(),
            rest_pos: pos.clone(),
            pos,
            vel: vec![Vec3::ZERO; n],
            inv_mass: vec![inv_m; n],
            dead: vec![false; n],
            tris,
            tri_edges,
            cons,
            tethers: Vec::new(),
            pins: Vec::new(),
            analytic: Vec::with_capacity(16),
            accel: vec![Vec3::ZERO; n],
            wind: vec![Vec3::ZERO; n],
            world_cols: Vec::with_capacity(64),
            keys: Vec::with_capacity(n),
            pairs: Vec::with_capacity(n * 40),
            stats: ClothStats::default(),
            torn: 0,
        }
    }

    pub fn particle_count(&self) -> usize {
        self.n
    }

    pub fn positions(&self) -> &[Vec3] {
        &self.pos
    }

    pub fn velocities(&self) -> &[Vec3] {
        &self.vel
    }

    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.tris
    }

    pub fn stats(&self) -> ClothStats {
        self.stats
    }

    pub fn is_pinned(&self, particle: usize) -> bool {
        self.inv_mass.get(particle).map(|m| *m == 0.0).unwrap_or(false)
    }

    /// Triangle still intact (none of its stretch edges torn).
    pub fn triangle_alive(&self, tri: usize) -> bool {
        self.tri_edges
            .get(tri)
            .map(|e| e.iter().all(|c| (*c as usize) < self.cons.len() && self.cons[*c as usize].alive))
            .unwrap_or(false)
    }

    /// Pin a particle to follow `bone`, at `local` offset from the bone origin. The current
    /// particle position is converted using the bone transform given.
    pub fn pin_to_bone(&mut self, particle: usize, bone: u32, bone_pos: Vec3, bone_rot: Quat) -> Result<(), String> {
        if particle >= self.n {
            return Err("particle index out of range".into());
        }
        if self.pins.iter().any(|p| p.particle as usize == particle) {
            return Err("particle already pinned".into());
        }
        let local = bone_rot.conjugate() * (self.pos[particle] - bone_pos);
        self.pins.push(ClothPin {
            particle: particle as u32,
            bone,
            local,
            target: self.pos[particle],
            prev_target: self.pos[particle],
            saved_inv_mass: self.inv_mass[particle],
        });
        self.inv_mass[particle] = 0.0;
        if self.cfg.use_long_range {
            self.rebuild_tethers();
        }
        Ok(())
    }

    /// Pin a particle at its current world position (bone 0 with identity transform).
    pub fn pin_in_place(&mut self, particle: usize) -> Result<(), String> {
        self.pin_to_bone(particle, 0, Vec3::ZERO, Quat::IDENTITY)
    }

    pub fn unpin(&mut self, particle: usize) {
        if let Some(i) = self.pins.iter().position(|p| p.particle as usize == particle) {
            let p = self.pins.remove(i);
            self.inv_mass[particle] = p.saved_inv_mass;
            if self.cfg.use_long_range {
                self.rebuild_tethers();
            }
        }
    }

    /// Update the transform of a bone; pinned particles follow it during the next step.
    pub fn set_bone_transform(&mut self, bone: u32, pos: Vec3, rot: Quat) {
        for p in self.pins.iter_mut().filter(|p| p.bone == bone) {
            p.target = pos + rot * p.local;
        }
    }

    /// Move a pinned particle's target directly (world space).
    pub fn set_pin_target(&mut self, particle: usize, target: Vec3) {
        if let Some(p) = self.pins.iter_mut().find(|p| p.particle as usize == particle) {
            p.target = target;
        }
    }

    /// Long-range attachments: every free particle is tethered to its nearest pinned particle
    /// with a maximum length from the rest layout, which stops the sheet stretching far past
    /// its anchors under load even with a single constraint iteration.
    pub fn rebuild_tethers(&mut self) {
        self.tethers.clear();
        if self.pins.is_empty() {
            return;
        }
        for i in 0..self.n {
            if self.inv_mass[i] == 0.0 {
                continue;
            }
            let mut best = u32::MAX;
            let mut bd = f32::MAX;
            for p in &self.pins {
                let d = self.rest_pos[i].distance_squared(self.rest_pos[p.particle as usize]);
                if d < bd {
                    bd = d;
                    best = p.particle;
                }
            }
            if best != u32::MAX {
                self.tethers.push(Tether {
                    particle: i as u32,
                    anchor: best,
                    max_len: bd.sqrt() * self.cfg.long_range_slack,
                });
            }
        }
    }

    /// Teleport a particle (authoring, tests); clears its velocity.
    pub fn set_particle(&mut self, i: usize, p: Vec3) {
        if i < self.n && p.is_finite() {
            self.pos[i] = p;
            self.prev[i] = p;
            self.vel[i] = Vec3::ZERO;
        }
    }

    pub fn tear_at(&mut self, particle: usize, radius: f32) -> usize {
        if particle >= self.n {
            return 0;
        }
        let c = self.pos[particle];
        let mut cnt = 0;
        for k in 0..self.cons.len() {
            let cc = self.cons[k];
            if cc.alive
                && cc.kind == Kind::Stretch
                && (self.pos[cc.a as usize].distance(c) <= radius || self.pos[cc.b as usize].distance(c) <= radius)
            {
                self.cons[k].alive = false;
                cnt += 1;
            }
        }
        self.torn += cnt as u32;
        cnt
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.u32(self.n as u32);
        for i in 0..self.n {
            h.vec3(self.pos[i]);
            h.vec3(self.vel[i]);
        }
        h.u32(self.torn);
    }

    /// Advance one fixed step.
    pub fn step(
        &mut self,
        dt: f32,
        gravity: Vec3,
        world: &[ParryBody],
        fields: &dyn Fn(Vec3) -> FieldSample,
    ) -> Vec<u32> {
        let mut killed = Vec::new();
        if !(dt.is_finite() && dt > 0.0) {
            return killed;
        }
        let sub = self.cfg.substeps.clamp(1, 64);
        let h = dt / sub as f32;
        let cfg = self.cfg;

        // Per-step field sampling (acceleration and wind at each particle).
        for i in 0..self.n {
            if self.inv_mass[i] == 0.0 || self.dead[i] {
                self.accel[i] = Vec3::ZERO;
                self.wind[i] = Vec3::ZERO;
                continue;
            }
            let s = fields(self.pos[i]);
            self.accel[i] = s.accel + s.delta_v / dt;
            self.wind[i] = s.wind;
            if s.kill {
                killed.push(i as u32);
            }
        }
        for &k in &killed {
            // Cut the particle loose and freeze it.
            let ku = k as usize;
            self.dead[ku] = true;
            self.inv_mass[ku] = 0.0;
            for c in self.cons.iter_mut() {
                if c.alive && (c.a == k || c.b == k) {
                    c.alive = false;
                    self.torn += 1;
                }
            }
        }
        // Aerodynamic force per triangle -> per-particle acceleration.
        let any_wind = self.wind.iter().any(|w| *w != Vec3::ZERO);
        if any_wind && cfg.wind_drag > 0.0 {
            for t in 0..self.tris.len() {
                if !self.triangle_alive(t) {
                    continue;
                }
                let [a, b, c] = self.tris[t];
                let (pa, pb, pc) = (self.pos[a as usize], self.pos[b as usize], self.pos[c as usize]);
                let nrm = (pb - pa).cross(pc - pa);
                let area2 = nrm.length();
                if area2 < 1.0e-9 {
                    continue;
                }
                let nrm = nrm / area2;
                let vtri = (self.vel[a as usize] + self.vel[b as usize] + self.vel[c as usize]) / 3.0;
                let wtri = (self.wind[a as usize] + self.wind[b as usize] + self.wind[c as usize]) / 3.0;
                let rel = wtri - vtri;
                let f = nrm * (rel.dot(nrm) * cfg.wind_drag * (area2 * 0.5));
                for k in [a, b, c] {
                    let w = self.inv_mass[k as usize];
                    if w > 0.0 {
                        self.accel[k as usize] += f * (w / 3.0);
                    }
                }
            }
        }

        // World colliders overlapping the cloth.
        self.gather_world(world, dt);
        // Self-collision candidate pairs.
        if cfg.self_collision {
            self.build_self_pairs(dt);
        } else {
            self.pairs.clear();
        }

        let g = gravity * cfg.gravity_scale;
        let mut contacts = 0u32;
        for s in 0..sub {
            let frac = (s + 1) as f32 / sub as f32;
            // Pins move kinematically.
            for p in &self.pins {
                let i = p.particle as usize;
                self.prev[i] = self.pos[i];
                self.pos[i] = p.prev_target.lerp(p.target, frac);
            }
            for i in 0..self.n {
                if self.inv_mass[i] == 0.0 {
                    continue;
                }
                self.prev[i] = self.pos[i];
                self.vel[i] += (g + self.accel[i]) * h;
                self.pos[i] += self.vel[i] * h;
            }
            self.solve_constraints(h);
            if cfg.self_collision {
                self.solve_self();
            }
            contacts += self.collide_world(world);
            for i in 0..self.n {
                if self.inv_mass[i] == 0.0 {
                    continue;
                }
                let mut v = (self.pos[i] - self.prev[i]) / h;
                v *= (1.0 - cfg.damping * h).max(0.0);
                let sp = v.length();
                if sp > cfg.max_speed {
                    v *= cfg.max_speed / sp;
                }
                self.vel[i] = v;
            }
        }
        for p in self.pins.iter_mut() {
            p.prev_target = p.target;
            self.vel[p.particle as usize] = Vec3::ZERO;
        }
        // Tearing check on the final positions.
        if cfg.tear_strain > 1.0 {
            for c in self.cons.iter_mut() {
                if c.alive && c.kind == Kind::Stretch {
                    let d = self.pos[c.a as usize].distance(self.pos[c.b as usize]);
                    if d > c.rest * cfg.tear_strain {
                        c.alive = false;
                        self.torn += 1;
                    }
                }
            }
        }
        self.refresh_stats(contacts);
        killed
    }

    fn solve_constraints(&mut self, h: f32) {
        let inv_h2 = 1.0 / (h * h);
        let cfg = self.cfg;
        for k in 0..self.cons.len() {
            let c = self.cons[k];
            if !c.alive {
                continue;
            }
            let (a, b) = (c.a as usize, c.b as usize);
            let (wa, wb) = (self.inv_mass[a], self.inv_mass[b]);
            let w = wa + wb;
            if w == 0.0 {
                continue;
            }
            let d = self.pos[a] - self.pos[b];
            let len = d.length();
            if len < 1.0e-9 {
                continue;
            }
            let compliance = match c.kind {
                Kind::Stretch => cfg.stretch_compliance,
                Kind::Shear => cfg.shear_compliance,
                Kind::Bend => cfg.bend_compliance,
            };
            let alpha = compliance * inv_h2;
            let lam = -(len - c.rest) / (w + alpha);
            let corr = d / len * lam;
            self.pos[a] += corr * wa;
            self.pos[b] -= corr * wb;
        }
        for k in 0..self.tethers.len() {
            let t = self.tethers[k];
            let (i, a) = (t.particle as usize, t.anchor as usize);
            if self.inv_mass[i] == 0.0 || self.dead[i] {
                continue;
            }
            let d = self.pos[i] - self.pos[a];
            let len = d.length();
            if len > t.max_len && len > 1.0e-9 {
                self.pos[i] -= d / len * (len - t.max_len);
            }
        }
    }

    fn gather_world(&mut self, world: &[ParryBody], dt: f32) {
        self.world_cols.clear();
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for p in &self.pos {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        let pad = self.cfg.thickness + self.cfg.max_speed.min(30.0) * dt + 0.05;
        lo -= Vec3::splat(pad);
        hi += Vec3::splat(pad);
        for (i, b) in world.iter().enumerate() {
            if !b.solid {
                continue;
            }
            match &b.kind {
                ParryColliderKind::Plane { normal, offset } => {
                    self.world_cols.push(WorldCol::Plane { n: Vec3::from_array(*normal), off: *offset });
                }
                _ => {
                    let pose = parry3d::math::Pose::translation(b.position[0], b.position[1], b.position[2]);
                    let aabb = b.shape.compute_aabb(&pose);
                    let (mn, mx) = (from_pv(aabb.mins), from_pv(aabb.maxs));
                    if mx.x < lo.x || mn.x > hi.x || mx.y < lo.y || mn.y > hi.y || mx.z < lo.z || mn.z > hi.z {
                        continue;
                    }
                    self.world_cols.push(WorldCol::Shape { body: i as u32, min: mn - Vec3::splat(pad), max: mx + Vec3::splat(pad) });
                }
            }
        }
    }

    fn collide_world(&mut self, world: &[ParryBody]) -> u32 {
        let r = self.cfg.thickness;
        let mu = self.cfg.friction;
        let mut contacts = 0;
        for i in 0..self.n {
            if self.inv_mass[i] == 0.0 || self.dead[i] {
                continue;
            }
            let mut p = self.pos[i];
            let prev = self.prev[i];
            for ci in 0..self.world_cols.len() {
                let (n, depth) = match &self.world_cols[ci] {
                    WorldCol::Plane { n, off } => {
                        let d = off - n.dot(p) + r;
                        if d <= 0.0 {
                            continue;
                        }
                        (*n, d)
                    }
                    WorldCol::Shape { body, min, max } => {
                        if p.x < min.x || p.x > max.x || p.y < min.y || p.y > max.y || p.z < min.z || p.z > max.z {
                            continue;
                        }
                        let wb = &world[*body as usize];
                        let pose = parry3d::math::Pose::translation(wb.position[0], wb.position[1], wb.position[2]);
                        let proj = wb.shape.project_point(&pose, pcv(p), false);
                        let q = from_pv(proj.point);
                        if proj.is_inside {
                            let nn = (q - p).normalize_or_zero();
                            if nn == Vec3::ZERO {
                                continue;
                            }
                            (nn, (q - p).length() + r)
                        } else {
                            let diff = p - q;
                            let dist = diff.length();
                            if dist >= r || dist < 1.0e-9 {
                                continue;
                            }
                            (diff / dist, r - dist)
                        }
                    }
                };
                p += n * depth;
                p = Self::friction(p, prev, n, depth, mu);
                contacts += 1;
            }
            for k in 0..self.analytic.len() {
                if let Some((n, depth)) = analytic_push(&self.analytic[k], p, r) {
                    p += n * depth;
                    p = Self::friction(p, prev, n, depth, mu);
                    contacts += 1;
                }
            }
            self.pos[i] = p;
        }
        contacts
    }

    #[inline]
    fn friction(p: Vec3, prev: Vec3, n: Vec3, depth: f32, mu: f32) -> Vec3 {
        let slip = p - prev;
        let tang = slip - n * slip.dot(n);
        let tl = tang.length();
        if tl < 1.0e-9 {
            return p;
        }
        p - tang / tl * tl.min(mu * depth)
    }

    fn build_self_pairs(&mut self, dt: f32) {
        let mut pairs = std::mem::take(&mut self.pairs);
        pairs.clear();
        self.keys.clear();
        let r2 = self.cfg.self_radius * 2.0;
        let cell = (r2 * 2.0).max(1.0e-3);
        let inv = 1.0 / cell;
        let pack = |c: (i32, i32, i32)| -> u64 {
            let m = (1u64 << 21) - 1;
            let off = 1i64 << 20;
            ((c.0 as i64 + off) as u64 & m) << 42 | ((c.1 as i64 + off) as u64 & m) << 21 | ((c.2 as i64 + off) as u64 & m)
        };
        let key = |p: Vec3| ((p.x * inv).floor() as i32, (p.y * inv).floor() as i32, (p.z * inv).floor() as i32);
        for i in 0..self.n {
            if !self.dead[i] {
                self.keys.push((pack(key(self.pos[i])), i as u32));
            }
        }
        self.keys.sort_unstable();
        const OFFS: [(i32, i32, i32); 13] = [
            (1, 0, 0), (-1, 1, 0), (0, 1, 0), (1, 1, 0), (-1, -1, 1), (0, -1, 1), (1, -1, 1),
            (-1, 0, 1), (0, 0, 1), (1, 0, 1), (-1, 1, 1), (0, 1, 1), (1, 1, 1),
        ];
        let reach = r2 + self.cfg.max_speed.min(10.0) * dt * 0.5;
        let reach2 = reach * reach;
        let skip2 = (r2 * 1.5) * (r2 * 1.5);
        for k in 0..self.keys.len() {
            let (kk, i) = self.keys[k];
            let c = key(self.pos[i as usize]);
            let consider = |pairs: &mut Vec<(u32, u32)>, j: u32| {
                if self.pos[i as usize].distance_squared(self.pos[j as usize]) > reach2 {
                    return;
                }
                // Particles that start close together (neighbours in the sheet) never collide.
                if self.rest_pos[i as usize].distance_squared(self.rest_pos[j as usize]) < skip2.max(0.0)
                    || self.topological_near(i as usize, j as usize)
                {
                    return;
                }
                if pairs.len() < pairs.capacity() {
                    pairs.push((i, j));
                }
            };
            let mut m = k + 1;
            while m < self.keys.len() && self.keys[m].0 == kk {
                consider(&mut pairs, self.keys[m].1);
                m += 1;
            }
            for o in OFFS {
                let nk = pack((c.0 + o.0, c.1 + o.1, c.2 + o.2));
                let mut m = self.keys.partition_point(|e| e.0 < nk);
                while m < self.keys.len() && self.keys[m].0 == nk {
                    consider(&mut pairs, self.keys[m].1);
                    m += 1;
                }
            }
        }
        self.pairs = pairs;
    }

    fn topological_near(&self, i: usize, j: usize) -> bool {
        if self.cols == 0 {
            return false;
        }
        let (ci, ri) = ((i % self.cols) as i32, (i / self.cols) as i32);
        let (cj, rj) = ((j % self.cols) as i32, (j / self.cols) as i32);
        (ci - cj).abs() <= 2 && (ri - rj).abs() <= 2
    }

    fn solve_self(&mut self) {
        let min_d = self.cfg.self_radius * 2.0;
        for k in 0..self.pairs.len() {
            let (i, j) = self.pairs[k];
            let (i, j) = (i as usize, j as usize);
            let (wi, wj) = (self.inv_mass[i], self.inv_mass[j]);
            let w = wi + wj;
            if w == 0.0 {
                continue;
            }
            let d = self.pos[i] - self.pos[j];
            let len = d.length();
            if len >= min_d || len < 1.0e-9 {
                continue;
            }
            let corr = d / len * ((min_d - len) / w);
            self.pos[i] += corr * wi;
            self.pos[j] -= corr * wj;
        }
    }

    fn refresh_stats(&mut self, contacts: u32) {
        let mut max_ratio = 0.0f32;
        let mut alive = 0;
        for c in &self.cons {
            if !c.alive {
                continue;
            }
            alive += 1;
            if c.kind == Kind::Stretch {
                let r = self.pos[c.a as usize].distance(self.pos[c.b as usize]) / c.rest.max(1.0e-9);
                max_ratio = max_ratio.max(r);
            }
        }
        let max_speed = self.vel.iter().map(|v| v.length()).fold(0.0, f32::max);
        self.stats = ClothStats {
            particles: self.n as u32,
            constraints_alive: alive,
            torn: self.torn,
            max_stretch_ratio: max_ratio,
            contacts,
            self_pairs: self.pairs.len() as u32,
            max_speed,
        };
    }
}

/// Push-out `(normal, depth)` of a point (with radius `r`) from an analytic collider.
pub fn analytic_push(c: &AnalyticCollider, p: Vec3, r: f32) -> Option<(Vec3, f32)> {
    match *c {
        AnalyticCollider::Sphere { center, radius } => {
            let d = p - center;
            let l = d.length();
            let rr = radius + r;
            if l >= rr {
                return None;
            }
            let n = if l > 1.0e-9 { d / l } else { Vec3::Y };
            Some((n, rr - l))
        }
        AnalyticCollider::Capsule { a, b, radius } => {
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.length_squared().max(1.0e-12)).clamp(0.0, 1.0);
            let q = a + ab * t;
            let d = p - q;
            let l = d.length();
            let rr = radius + r;
            if l >= rr {
                return None;
            }
            let n = if l > 1.0e-9 { d / l } else { Vec3::Y };
            Some((n, rr - l))
        }
        AnalyticCollider::Box { center, rot, half } => {
            let local = rot.conjugate() * (p - center);
            let ex = half + Vec3::splat(r);
            let pen = ex - local.abs();
            if pen.x <= 0.0 || pen.y <= 0.0 || pen.z <= 0.0 {
                return None;
            }
            let (axis, depth) = if pen.x <= pen.y && pen.x <= pen.z {
                (0, pen.x)
            } else if pen.y <= pen.z {
                (1, pen.y)
            } else {
                (2, pen.z)
            };
            let mut n = Vec3::ZERO;
            n[axis] = if local[axis] >= 0.0 { 1.0 } else { -1.0 };
            Some((rot * n, depth))
        }
    }
}
