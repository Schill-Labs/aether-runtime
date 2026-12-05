//! Position-based (XPBD, small-step) rigid body pool used for debris and fallen chunks.
//!
//! Bodies are oriented boxes (a proxy fitted to the union of their leaf hulls). They collide
//! with: world colliders in a [`ParryPhysicsWorld`] (planes analytically, every other shape
//! through parry point projection), attached destructible pieces (exact hull planes), and
//! each other (corner-in-OBB tests found through a sorted spatial hash).

use super::destruct::Destructible;
use super::pool::{Handle, Pool};
use super::scene::Sinks;
use crate::physics_parry::{ParryBody, ParryColliderKind};
use glam::{Mat3, Quat, Vec3};

pub const NONE: u32 = u32::MAX;

#[derive(Clone, Debug)]
pub struct RigidBody {
    pub pos: Vec3,
    pub rot: Quat,
    pub lin_vel: Vec3,
    pub ang_vel: Vec3,
    pub prev_pos: Vec3,
    pub prev_rot: Quat,
    pub mass: f32,
    pub inv_mass: f32,
    pub inv_inertia_body: Mat3,
    /// Proxy box centre relative to the centre of mass, in body frame.
    pub box_center: Vec3,
    pub box_half: Vec3,
    pub radius: f32,
    pub sleeping: bool,
    pub sleep_time: f32,
    pub asleep_for: f32,
    pub had_contact: bool,
    pub fade: f32,
    pub fading: bool,
    pub dest: Handle,
    pub head_leaf: u32,
    pub leaf_count: u32,
    pub level: u8,
    pub material: u8,
    pub restitution: f32,
    pub friction: f32,
    /// Largest closing speed seen in a contact during the last step (drives chunk breaking).
    pub impact_speed: f32,
    pub break_speed: f32,
    pub age: f32,
}

impl RigidBody {
    #[inline]
    pub fn inv_inertia_world(&self) -> Mat3 {
        let r = Mat3::from_quat(self.rot);
        r * self.inv_inertia_body * r.transpose()
    }

    #[inline]
    pub fn corner(&self, i: usize) -> Vec3 {
        let s = Vec3::new(
            if i & 1 == 0 { -1.0 } else { 1.0 },
            if i & 2 == 0 { -1.0 } else { 1.0 },
            if i & 4 == 0 { -1.0 } else { 1.0 },
        );
        self.pos + self.rot * (self.box_center + self.box_half * s)
    }

    #[inline]
    pub fn corner_prev(&self, i: usize) -> Vec3 {
        let s = Vec3::new(
            if i & 1 == 0 { -1.0 } else { 1.0 },
            if i & 2 == 0 { -1.0 } else { 1.0 },
            if i & 4 == 0 { -1.0 } else { 1.0 },
        );
        self.prev_pos + self.prev_rot * (self.box_center + self.box_half * s)
    }

    #[inline]
    pub fn point_velocity(&self, p: Vec3) -> Vec3 {
        self.lin_vel + self.ang_vel.cross(p - self.pos)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RigidConfig {
    pub substeps: u32,
    pub gravity: Vec3,
    pub sleep_lin: f32,
    pub sleep_ang: f32,
    pub sleep_time: f32,
    pub wake_speed: f32,
    pub remove_after_sleep: f32,
    pub fade_time: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub max_speed: f32,
    pub restitution_threshold: f32,
    pub max_world_dv: f32,
    /// Body-body contact passes per substep (bottom-up ordered); more passes stack taller.
    pub pair_iters: u32,
}

impl Default for RigidConfig {
    fn default() -> Self {
        Self {
            substeps: 4,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            sleep_lin: 0.15,
            sleep_ang: 0.25,
            sleep_time: 0.6,
            wake_speed: 1.5,
            remove_after_sleep: 8.0,
            fade_time: 1.0,
            linear_damping: 0.05,
            angular_damping: 0.15,
            max_speed: 60.0,
            restitution_threshold: 1.0,
            max_world_dv: 20.0,
            pair_iters: 1,
        }
    }
}

/// A solid collider of the host world selected for this step.
#[derive(Clone, Copy, Debug)]
pub struct Collider {
    pub index: u32,
    pub min: Vec3,
    pub max: Vec3,
    pub plane: Option<(Vec3, f32)>,
    pub dynamic: bool,
    pub inv_mass: f32,
}

#[derive(Clone, Copy, Debug)]
struct ContactRec {
    a: u32,
    b: u32,
    ra: Vec3,
    rb: Vec3,
    n: Vec3,
    vn: f32,
    e: f32,
}

/// Per-step impact on an attached destructible piece, converted to bond damage afterwards.
#[derive(Clone, Copy, Debug)]
pub struct Impact {
    pub dest: Handle,
    pub leaf: u32,
    pub point: Vec3,
    pub impulse: f32,
}

pub struct RigidPool {
    pub bodies: Pool<RigidBody>,
    live: Vec<u32>,
    keys: Vec<(u64, u32)>,
    pairs: Vec<(u32, u32)>,
    recs: Vec<ContactRec>,
    big: Vec<u32>,
    pub impacts: Vec<Impact>,
    pub colliders: Vec<Collider>,
    pub world_dv: Vec<Vec3>,
    pub pairs_dropped: u32,
    pub impacts_dropped: u32,
    pub contacts_last_step: u32,
    pub pair_count_last_step: u32,
    max_pairs: usize,
    max_impacts: usize,
    max_recs: usize,
}

#[inline]
fn pcv(v: glam::Vec3) -> parry3d::math::Vector {
    parry3d::math::Vector::new(v.x, v.y, v.z)
}

#[inline]
fn from_pv(v: parry3d::math::Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

#[inline]
pub fn rot_delta(q: Quat, dtheta: Vec3) -> Quat {
    let dq = Quat::from_xyzw(dtheta.x, dtheta.y, dtheta.z, 0.0) * q;
    Quat::from_xyzw(
        q.x + 0.5 * dq.x,
        q.y + 0.5 * dq.y,
        q.z + 0.5 * dq.z,
        q.w + 0.5 * dq.w,
    )
    .normalize()
}

impl RigidPool {
    pub fn new(capacity: usize, max_pairs: usize) -> Self {
        Self {
            bodies: Pool::with_capacity(capacity),
            live: Vec::with_capacity(capacity),
            keys: Vec::with_capacity(capacity),
            pairs: Vec::with_capacity(max_pairs),
            recs: Vec::with_capacity(capacity * 4),
            big: Vec::with_capacity(256),
            impacts: Vec::with_capacity(4096),
            colliders: Vec::with_capacity(256),
            world_dv: Vec::new(),
            pairs_dropped: 0,
            impacts_dropped: 0,
            contacts_last_step: 0,
            pair_count_last_step: 0,
            max_pairs,
            max_impacts: 4096,
            max_recs: capacity * 4,
        }
    }

    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    pub fn awake_count(&self) -> usize {
        self.bodies.iter().filter(|(_, b)| !b.sleeping).count()
    }

    pub fn sleeping_count(&self) -> usize {
        self.bodies.iter().filter(|(_, b)| b.sleeping).count()
    }

    /// Prepare the per-step list of world colliders (reuses buffers).
    pub fn collect_world(&mut self, bodies: &[ParryBody]) {
        self.colliders.clear();
        for (i, b) in bodies.iter().enumerate() {
            if !b.solid || b.label == "chaos_proxy" {
                continue;
            }
            if self.colliders.len() == self.colliders.capacity() {
                break;
            }
            let pose = parry3d::math::Pose::translation(b.position[0], b.position[1], b.position[2]);
            let (min, max, plane) = match &b.kind {
                ParryColliderKind::Plane { normal, offset } => (
                    Vec3::splat(-1.0e9),
                    Vec3::splat(1.0e9),
                    Some((Vec3::from_array(*normal), *offset)),
                ),
                _ => {
                    let aabb = b.shape.compute_aabb(&pose);
                    (from_pv(aabb.mins), from_pv(aabb.maxs), None)
                }
            };
            self.colliders.push(Collider {
                index: i as u32,
                min,
                max,
                plane,
                dynamic: b.dynamic,
                inv_mass: b.inv_mass,
            });
        }
        if self.world_dv.len() < bodies.len() {
            self.world_dv.resize(bodies.len(), Vec3::ZERO);
        }
        for v in self.world_dv.iter_mut() {
            *v = Vec3::ZERO;
        }
    }

    /// Advance all bodies one fixed step.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        cfg: &RigidConfig,
        dt: f32,
        world: &[ParryBody],
        dests: &mut Pool<Destructible>,
        accel_at: &dyn Fn(Vec3, Vec3) -> Vec3,
        sinks: &mut Sinks,
    ) {
        self.live.clear();
        for i in 0..self.bodies.slot_count() {
            if self.bodies.at(i).is_some() {
                self.live.push(i as u32);
            }
        }
        self.impacts.clear();
        self.contacts_last_step = 0;
        if self.live.is_empty() {
            self.pair_count_last_step = 0;
            return;
        }
        let h = dt / cfg.substeps.max(1) as f32;

        // Wake sleepers pushed by a field or world collider is handled via wake flags below.
        // Fields: one acceleration sample per body per step.
        for &i in &self.live {
            let b = self.bodies.at_mut(i as usize).expect("live");
            b.impact_speed = 0.0;
            b.had_contact = false;
            if b.sleeping {
                continue;
            }
            let a = accel_at(b.pos, b.lin_vel);
            if a != Vec3::ZERO {
                b.lin_vel += a * dt;
            }
        }

        self.build_pairs(dt);
        {
            // Solve low pairs first so support propagates up a stack within one pass.
            let bodies = &self.bodies;
            let low = |p: &(u32, u32)| {
                let ya = bodies.at(p.0 as usize).map(|b| b.pos.y).unwrap_or(0.0);
                let yb = bodies.at(p.1 as usize).map(|b| b.pos.y).unwrap_or(0.0);
                ya.min(yb)
            };
            self.pairs.sort_by(|a, b| low(a).total_cmp(&low(b)).then(a.cmp(b)));
        }

        for _ in 0..cfg.substeps.max(1) {
            self.recs.clear();
            // Integrate.
            for &i in &self.live {
                let b = self.bodies.at_mut(i as usize).expect("live");
                if b.sleeping {
                    continue;
                }
                b.prev_pos = b.pos;
                b.prev_rot = b.rot;
                b.lin_vel += cfg.gravity * h;
                b.pos += b.lin_vel * h;
                b.rot = rot_delta(b.rot, b.ang_vel * h);
            }
            // World + attached-leaf contacts.
            for k in 0..self.live.len() {
                let i = self.live[k] as usize;
                if self.bodies.at(i).map(|b| b.sleeping).unwrap_or(true) {
                    continue;
                }
                self.collide_world(i, world, h);
                self.collide_leaves(i, dests, h, sinks);
            }
            // Body-body contacts.
            for _ in 0..cfg.pair_iters.max(1) {
                for k in 0..self.pairs.len() {
                    let (a, b) = self.pairs[k];
                    self.collide_pair(a as usize, b as usize, h);
                }
            }
            // Velocities from positions.
            for &i in &self.live {
                let b = self.bodies.at_mut(i as usize).expect("live");
                if b.sleeping {
                    continue;
                }
                b.lin_vel = (b.pos - b.prev_pos) / h;
                let mut dq = b.rot * b.prev_rot.conjugate();
                if dq.w < 0.0 {
                    dq = -dq;
                }
                b.ang_vel = Vec3::new(dq.x, dq.y, dq.z) * (2.0 / h);
                let sp = b.lin_vel.length();
                if sp > cfg.max_speed {
                    b.lin_vel *= cfg.max_speed / sp;
                }
                let ws = b.ang_vel.length();
                if ws > 40.0 {
                    b.ang_vel *= 40.0 / ws;
                }
                b.lin_vel *= (1.0 - cfg.linear_damping * h).max(0.0);
                b.ang_vel *= (1.0 - cfg.angular_damping * h).max(0.0);
            }
            // Restitution.
            for k in 0..self.recs.len() {
                let r = self.recs[k];
                self.apply_restitution(r);
            }
        }

        self.contacts_last_step = self.recs.len() as u32;

        // Sleep bookkeeping and removal.
        for k in 0..self.live.len() {
            let i = self.live[k] as usize;
            let b = self.bodies.at_mut(i).expect("live");
            b.age += dt;
            if b.sleeping {
                b.asleep_for += dt;
                if b.asleep_for >= cfg.remove_after_sleep {
                    b.fading = true;
                }
                if b.fading {
                    b.fade -= dt / cfg.fade_time.max(1.0e-3);
                }
                continue;
            }
            let slow = b.lin_vel.length() < cfg.sleep_lin && b.ang_vel.length() < cfg.sleep_ang;
            if slow && b.had_contact {
                b.sleep_time += dt;
                if b.sleep_time >= cfg.sleep_time {
                    b.sleeping = true;
                    b.asleep_for = 0.0;
                    b.lin_vel = Vec3::ZERO;
                    b.ang_vel = Vec3::ZERO;
                }
            } else {
                b.sleep_time = 0.0;
            }
        }
            }

    fn build_pairs(&mut self, dt: f32) {
        self.pairs.clear();
        self.keys.clear();
        self.big.clear();
        let mut sum_r = 0.0f32;
        for &i in &self.live {
            sum_r += self.bodies.at(i as usize).expect("live").radius;
        }
        let mean_r = sum_r / self.live.len() as f32;
        let cell = (mean_r * 2.5).clamp(0.05, 16.0);
        let inv = 1.0 / cell;
        let key = |p: Vec3| -> (i32, i32, i32) {
            ((p.x * inv).floor() as i32, (p.y * inv).floor() as i32, (p.z * inv).floor() as i32)
        };
        let pack = |c: (i32, i32, i32)| -> u64 {
            let m = (1u64 << 21) - 1;
            let off = 1i64 << 20;
            ((c.0 as i64 + off) as u64 & m) << 42 | ((c.1 as i64 + off) as u64 & m) << 21 | ((c.2 as i64 + off) as u64 & m)
        };
        for &i in &self.live {
            let b = self.bodies.at(i as usize).expect("live");
            if b.radius > cell * 0.5 {
                self.big.push(i);
            } else {
                self.keys.push((pack(key(b.pos)), i));
            }
        }
        self.keys.sort_unstable();
        const OFFS: [(i32, i32, i32); 13] = [
            (1, 0, 0),
            (-1, 1, 0),
            (0, 1, 0),
            (1, 1, 0),
            (-1, -1, 1),
            (0, -1, 1),
            (1, -1, 1),
            (-1, 0, 1),
            (0, 0, 1),
            (1, 0, 1),
            (-1, 1, 1),
            (0, 1, 1),
            (1, 1, 1),
        ];
        let margin = 0.03;
        for k in 0..self.keys.len() {
            let (kk, i) = self.keys[k];
            let bi = self.bodies.at(i as usize).expect("live");
            let (pi, ri, vi, si) = (bi.pos, bi.radius, bi.lin_vel.length(), bi.sleeping);
            let c = key(pi);
            // Same cell: later entries only.
            let mut m = k + 1;
            while m < self.keys.len() && self.keys[m].0 == kk {
                let j = self.keys[m].1;
                self.try_pair(i, j, pi, ri, vi, si, dt, margin);
                m += 1;
            }
            for o in OFFS {
                let nk = pack((c.0 + o.0, c.1 + o.1, c.2 + o.2));
                let start = self.keys.partition_point(|e| e.0 < nk);
                let mut m = start;
                while m < self.keys.len() && self.keys[m].0 == nk {
                    let j = self.keys[m].1;
                    self.try_pair(i, j, pi, ri, vi, si, dt, margin);
                    m += 1;
                }
            }
        }
        for bi_idx in 0..self.big.len() {
            let i = self.big[bi_idx];
            let b = self.bodies.at(i as usize).expect("live");
            let (pi, ri, vi, si) = (b.pos, b.radius, b.lin_vel.length(), b.sleeping);
            for k in 0..self.live.len() {
                let j = self.live[k];
                if j == i {
                    continue;
                }
                // Big-big pairs are generated once (lower index first).
                let jb = self.bodies.at(j as usize).expect("live");
                if jb.radius > cell * 0.5 && j < i {
                    continue;
                }
                self.try_pair(i, j, pi, ri, vi, si, dt, margin);
            }
        }
        self.pair_count_last_step = self.pairs.len() as u32;
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn try_pair(&mut self, i: u32, j: u32, pi: Vec3, ri: f32, vi: f32, si: bool, dt: f32, margin: f32) {
        let bj = self.bodies.at(j as usize).expect("live");
        if si && bj.sleeping {
            return;
        }
        let reach = ri + bj.radius + margin + (vi + bj.lin_vel.length()) * dt;
        if pi.distance_squared(bj.pos) > reach * reach {
            return;
        }
        if self.pairs.len() >= self.max_pairs {
            self.pairs_dropped += 1;
            return;
        }
        self.pairs.push((i, j));
    }

    fn collide_world(&mut self, bi: usize, world: &[ParryBody], h: f32) {
        let (pos, radius) = {
            let b = self.bodies.at(bi).expect("live");
            (b.pos, b.radius)
        };
        for ci in 0..self.colliders.len() {
            let c = self.colliders[ci];
            if c.plane.is_none()
                && (pos.x + radius < c.min.x
                    || pos.x - radius > c.max.x
                    || pos.y + radius < c.min.y
                    || pos.y - radius > c.max.y
                    || pos.z + radius < c.min.z
                    || pos.z - radius > c.max.z)
            {
                continue;
            }
            for corner in 0..8 {
                let (p, local, mu_body, e_body) = {
                    let b = self.bodies.at(bi).expect("live");
                    let s = Vec3::new(
                        if corner & 1 == 0 { -1.0 } else { 1.0 },
                        if corner & 2 == 0 { -1.0 } else { 1.0 },
                        if corner & 4 == 0 { -1.0 } else { 1.0 },
                    );
                    let local = b.box_center + b.box_half * s;
                    (b.pos + b.rot * local, local, b.friction, b.restitution)
                };
                let (n, depth, mu_w, e_w) = if let Some((pn, off)) = c.plane {
                    let d = off - pn.dot(p);
                    if d <= 0.0 {
                        continue;
                    }
                    (pn, d, 0.6, 0.2)
                } else {
                    let wb = &world[c.index as usize];
                    let pose = parry3d::math::Pose::translation(wb.position[0], wb.position[1], wb.position[2]);
                    let proj = wb.shape.project_point(&pose, pcv(p), false);
                    let q = from_pv(proj.point);
                    let diff = p - q;
                    let dist = diff.length();
                    if proj.is_inside {
                        let nn = (q - p).normalize_or_zero();
                        if nn == Vec3::ZERO {
                            continue;
                        }
                        (nn, dist + 0.002, wb.friction, wb.restitution)
                    } else if dist < 0.004 {
                        let nn = diff.normalize_or_zero();
                        if nn == Vec3::ZERO {
                            continue;
                        }
                        (nn, 0.004 - dist, wb.friction, wb.restitution)
                    } else {
                        continue;
                    }
                };
                let mu = (mu_body * mu_w).sqrt();
                let e = e_body.min(e_w);
                let lam = self.solve_static(bi, local, n, depth, mu, h);
                if c.dynamic && c.inv_mass > 0.0 {
                    // Reaction on the world body: impulse ~ lambda / h, opposite to the push.
                    let dv = -n * (lam / h) * c.inv_mass;
                    self.world_dv[c.index as usize] += dv;
                }
                let _ = e;
            }
        }
    }

    /// Body vs a static (infinite mass) contact. Returns the position-level multiplier.
    #[allow(clippy::too_many_arguments)]
    fn solve_static(&mut self, bi: usize, local: Vec3, n: Vec3, depth: f32, mu: f32, h: f32) -> f32 {
        let b = self.bodies.at_mut(bi).expect("live");
        let p = b.pos + b.rot * local;
        b.had_contact = true;
        let iw = b.inv_inertia_world();
        let r = p - b.pos;
        let rxn = r.cross(n);
        let w = b.inv_mass + rxn.dot(iw * rxn);
        if w <= 0.0 {
            return 0.0;
        }
        // Closing speed before the correction, for restitution / impact reporting.
        let vn = b.point_velocity(p).dot(n);
        if vn < 0.0 {
            b.impact_speed = b.impact_speed.max(-vn);
        }
        let lam = depth / w;
        b.pos += n * (lam * b.inv_mass);
        let dtheta = iw * r.cross(n * lam);
        b.rot = rot_delta(b.rot, dtheta);

        // Position-level Coulomb friction on the contact point's tangential slip.
        let p_now = b.pos + b.rot * local;
        let p_prev = b.prev_pos + b.prev_rot * local;
        let slip = p_now - p_prev;
        let tang = slip - n * slip.dot(n);
        let tl = tang.length();
        if tl > 1.0e-7 {
            let max_corr = mu * depth;
            let corr = tl.min(max_corr);
            let dir = -tang / tl;
            let iw2 = b.inv_inertia_world();
            let r2 = p_now - b.pos;
            let rxt = r2.cross(dir);
            let w2 = b.inv_mass + rxt.dot(iw2 * rxt);
            if w2 > 0.0 {
                let lt = corr / w2;
                b.pos += dir * (lt * b.inv_mass);
                let dth = iw2 * r2.cross(dir * lt);
                b.rot = rot_delta(b.rot, dth);
            }
        }
        if vn < -1.0e-3 && self.recs.len() < self.max_recs {
            let e = b.restitution;
            self.recs.push(ContactRec {
                a: bi as u32,
                b: NONE,
                ra: r,
                rb: Vec3::ZERO,
                n,
                vn,
                e,
            });
        }
        let _ = h;
        lam
    }

    fn collide_leaves(&mut self, bi: usize, dests: &mut Pool<Destructible>, h: f32, sinks: &mut Sinks) {
        let (pos, radius) = {
            let b = self.bodies.at(bi).expect("live");
            (b.pos, b.radius)
        };
        let owner = self.bodies.at(bi).expect("live").dest;
        for di in 0..dests.slot_count() {
            let Some(d) = dests.at_mut(di) else { continue };
            if !d.overlaps_sphere(pos, radius + 0.05) {
                continue;
            }
            let dh = d.handle();
            let _ = owner;
            d.collide_body(self, bi, dh, h, sinks);
        }
    }

    /// Exposed for [`Destructible::collide_body`]: solve a body-vs-static contact and report an
    /// impact for the attached piece it hit.
    pub fn contact_static_for_leaf(
        &mut self,
        bi: usize,
        local: Vec3,
        n: Vec3,
        depth: f32,
        mu: f32,
        h: f32,
    ) -> (f32, f32) {
        let (vn, mass_eff) = {
            let b = self.bodies.at(bi).expect("live");
            let p = b.pos + b.rot * local;
            let iw = b.inv_inertia_world();
            let r = p - b.pos;
            let rxn = r.cross(n);
            let w = b.inv_mass + rxn.dot(iw * rxn);
            (b.point_velocity(p).dot(n), if w > 0.0 { 1.0 / w } else { 0.0 })
        };
        self.solve_static(bi, local, n, depth, mu, h);
        (vn, mass_eff)
    }

    pub fn push_impact(&mut self, im: Impact) {
        if self.impacts.len() < self.max_impacts {
            self.impacts.push(im);
        } else {
            self.impacts_dropped += 1;
        }
    }

    fn collide_pair(&mut self, ai: usize, bi: usize, h: f32) {
        // Corners of A inside B, then corners of B inside A.
        self.corners_in(ai, bi, h);
        self.corners_in(bi, ai, h);
    }

    fn corners_in(&mut self, ai: usize, bi: usize, h: f32) {
        let (a_sleep, b_sleep) = (
            self.bodies.at(ai).expect("live").sleeping,
            self.bodies.at(bi).expect("live").sleeping,
        );
        if a_sleep && b_sleep {
            return;
        }
        let (bpos, brot, bc, bh) = {
            let b = self.bodies.at(bi).expect("live");
            (b.pos, b.rot, b.box_center, b.box_half)
        };
        let brot_inv = brot.conjugate();
        // Corners sitting on a side face of B (within `skin`) do not push sideways: face-aligned
        // stacks have their corners exactly on the neighbour's boundary, and treating those
        // as lateral penetration would shove the stack apart.
        let skin = 2.0e-3;
        for corner in 0..8 {
            let p = self.bodies.at(ai).expect("live").corner(corner);
            let q = brot_inv * (p - bpos) - bc;
            let pen = bh - q.abs();
            if pen.x <= -skin || pen.y <= -skin || pen.z <= -skin {
                continue;
            }
            let mut best: Option<(usize, f32)> = None;
            for k in 0..3 {
                if pen[k] > skin && best.is_none_or(|(_, d)| pen[k] < d) {
                    best = Some((k, pen[k]));
                }
            }
            let Some((axis, depth)) = best else { continue };
            let mut nl = Vec3::ZERO;
            nl[axis] = if q[axis] >= 0.0 { 1.0 } else { -1.0 };
            let n = brot * nl; // out of B, towards A
            self.solve_pair(ai, bi, p, n, depth, h);
        }
    }

    fn solve_pair(&mut self, ai: usize, bi: usize, p: Vec3, n: Vec3, depth: f32, h: f32) {
        // Bounded depenetration keeps deeply overlapping proxies from being ejected violently.
        let depth = depth.min(0.005);
        let (wa, ra, ia, a_static) = {
            let a = self.bodies.at(ai).expect("live");
            let iw = a.inv_inertia_world();
            let r = p - a.pos;
            let rxn = r.cross(n);
            let st = a.sleeping;
            (if st { 0.0 } else { a.inv_mass + rxn.dot(iw * rxn) }, r, iw, st)
        };
        let (wb, rb, ib, b_static) = {
            let b = self.bodies.at(bi).expect("live");
            let iw = b.inv_inertia_world();
            let r = p - b.pos;
            let rxn = r.cross(n);
            let st = b.sleeping;
            (if st { 0.0 } else { b.inv_mass + rxn.dot(iw * rxn) }, r, iw, st)
        };
        let wsum = wa + wb;
        if wsum <= 0.0 {
            return;
        }
        let (va, vb) = (
            self.bodies.at(ai).expect("live").point_velocity(p),
            self.bodies.at(bi).expect("live").point_velocity(p),
        );
        let vn = (va - vb).dot(n);
        // Wake a sleeper that is struck hard enough.
        if vn < -1.5 {
            if a_static {
                self.bodies.at_mut(ai).expect("live").sleeping = false;
            }
            if b_static {
                self.bodies.at_mut(bi).expect("live").sleeping = false;
            }
        }
        let lam = depth / wsum;
        let mu;
        let e;
        {
            let a = self.bodies.at_mut(ai).expect("live");
            a.had_contact = true;
            if vn < 0.0 {
                a.impact_speed = a.impact_speed.max(-vn);
            }
            if !a_static {
                a.pos += n * (lam * a.inv_mass);
                let dth = ia * ra.cross(n * lam);
                a.rot = rot_delta(a.rot, dth);
            }
            mu = a.friction;
            e = a.restitution;
        }
        let (mu_b, e_b) = {
            let b = self.bodies.at_mut(bi).expect("live");
            b.had_contact = true;
            if vn < 0.0 {
                b.impact_speed = b.impact_speed.max(-vn);
            }
            if !b_static {
                b.pos -= n * (lam * b.inv_mass);
                let dth = ib * rb.cross(-n * lam);
                b.rot = rot_delta(b.rot, dth);
            }
            (b.friction, b.restitution)
        };
        // Friction: relative slip of the contact point between the two bodies this substep.
        let mu = (mu * mu_b).sqrt();
        let (pa_now, pa_prev, pb_now, pb_prev) = {
            let a = self.bodies.at(ai).expect("live");
            let b = self.bodies.at(bi).expect("live");
            let la = a.rot.conjugate() * (p - a.pos);
            let lb = b.rot.conjugate() * (p - b.pos);
            (
                a.pos + a.rot * la,
                a.prev_pos + a.prev_rot * la,
                b.pos + b.rot * lb,
                b.prev_pos + b.prev_rot * lb,
            )
        };
        let slip = (pa_now - pa_prev) - (pb_now - pb_prev);
        let tang = slip - n * slip.dot(n);
        let tl = tang.length();
        if tl > 1.0e-7 && wsum > 0.0 {
            let corr = tl.min(mu * depth);
            let dir = -tang / tl;
            let lt = corr / wsum;
            {
                let a = self.bodies.at_mut(ai).expect("live");
                if !a_static {
                    a.pos += dir * (lt * a.inv_mass);
                    let dth = ia * ra.cross(dir * lt);
                    a.rot = rot_delta(a.rot, dth);
                }
            }
            {
                let b = self.bodies.at_mut(bi).expect("live");
                if !b_static {
                    b.pos -= dir * (lt * b.inv_mass);
                    let dth = ib * rb.cross(-dir * lt);
                    b.rot = rot_delta(b.rot, dth);
                }
            }
        }
        if vn < -1.0e-3 && self.recs.len() < self.max_recs {
            self.recs.push(ContactRec {
                a: ai as u32,
                b: bi as u32,
                ra,
                rb,
                n,
                vn,
                e: e.min(e_b),
            });
        }
        let _ = h;
    }

    fn apply_restitution(&mut self, r: ContactRec) {
        // Only bounce for meaningful closing speeds; resting contacts stay inelastic.
        if -r.vn < 1.0 {
            return;
        }
        let a_ok = self.bodies.at(r.a as usize).map(|b| !b.sleeping).unwrap_or(false);
        let (wa, ia) = if a_ok {
            let a = self.bodies.at(r.a as usize).expect("live");
            let iw = a.inv_inertia_world();
            let rxn = r.ra.cross(r.n);
            (a.inv_mass + rxn.dot(iw * rxn), iw)
        } else {
            (0.0, Mat3::ZERO)
        };
        let (wb, ib, b_ok) = if r.b != NONE {
            let b = self.bodies.at(r.b as usize).expect("live");
            if b.sleeping {
                (0.0, Mat3::ZERO, false)
            } else {
                let iw = b.inv_inertia_world();
                let rxn = r.rb.cross(r.n);
                (b.inv_mass + rxn.dot(iw * rxn), iw, true)
            }
        } else {
            (0.0, Mat3::ZERO, false)
        };
        let wsum = wa + wb;
        if wsum <= 0.0 {
            return;
        }
        let va = if a_ok {
            let a = self.bodies.at(r.a as usize).expect("live");
            a.lin_vel + a.ang_vel.cross(r.ra)
        } else {
            Vec3::ZERO
        };
        let vb = if b_ok {
            let b = self.bodies.at(r.b as usize).expect("live");
            b.lin_vel + b.ang_vel.cross(r.rb)
        } else {
            Vec3::ZERO
        };
        let vn_now = (va - vb).dot(r.n);
        let target = -r.e * r.vn; // positive separating speed
        if vn_now >= target {
            return;
        }
        let j = (target - vn_now) / wsum;
        if a_ok {
            let a = self.bodies.at_mut(r.a as usize).expect("live");
            a.lin_vel += r.n * (j * a.inv_mass);
            a.ang_vel += ia * r.ra.cross(r.n * j);
        }
        if b_ok {
            let b = self.bodies.at_mut(r.b as usize).expect("live");
            b.lin_vel -= r.n * (j * b.inv_mass);
            b.ang_vel += ib * r.rb.cross(-r.n * j);
        }
    }
}
