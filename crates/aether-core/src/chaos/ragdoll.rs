//! Articulated ragdolls: oriented capsule bodies joined by ball, cone-twist, limited-hinge
//! and fixed joints, solved with small-step XPBD (position-level joint and limit
//! corrections, Mueller et al. 2020 style). Adds pose-matching motors (powered / blended
//! ragdoll), get-up state blending hooks and world collision through parry queries.
//!
//! Built on [`crate::physics_ext::RagdollRig`]: [`Ragdoll::from_rig`] takes the rig's
//! bone bindings, masses and radii and replaces its point-mass joint solver (which has no
//! orientation, so it cannot express twist limits) with oriented bodies.

use super::fields::FieldSample;
use super::pool::StateHasher;
use super::solver::math::rot_delta;
use super::worldcol::{self, WorldCol};
use crate::physics_ext::RagdollRig;
use crate::physics_parry::ParryBody;
use glam::{Mat3, Quat, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RagdollJoint {
    Fixed,
    Ball,
    /// Swing cone half-angle and twist limit (radians) about the bone axis.
    ConeTwist { swing: f32, twist: f32 },
    /// Hinge about `axis` (world, rest pose) with angle limits relative to the rest pose.
    Hinge { axis: Vec3, min: f32, max: f32 },
}

#[derive(Clone, Debug)]
pub struct BoneDesc {
    pub name: String,
    pub parent: Option<usize>,
    /// Segment start (joint position) and end in world space at rest.
    pub start: Vec3,
    pub end: Vec3,
    pub radius: f32,
    pub mass: f32,
    pub joint: RagdollJoint,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RagdollMode {
    /// Bodies follow the animated pose exactly (no simulation).
    Kinematic,
    Active,
    /// Blending back to animation: `pose_blend` falls from 1 to 0 over `duration`.
    Recovering { elapsed: f32, duration: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RagdollEvent {
    /// Active ragdoll has come to rest (a good moment to start a get-up).
    Settled,
    /// A recovery blend finished; the animation owns the pose again.
    GetUpFinished,
}

#[derive(Clone, Copy, Debug)]
pub struct RagdollConfig {
    pub substeps: u32,
    pub gravity_scale: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub joint_damping: f32,
    pub friction: f32,
    pub settle_speed: f32,
    pub settle_time: f32,
    pub self_collision: bool,
}

impl Default for RagdollConfig {
    fn default() -> Self {
        Self {
            substeps: 10,
            gravity_scale: 1.0,
            linear_damping: 0.1,
            angular_damping: 0.4,
            joint_damping: 2.0,
            friction: 0.7,
            settle_speed: 0.15,
            settle_time: 0.6,
            self_collision: true,
        }
    }
}

#[derive(Clone, Debug)]
struct Body {
    pos: Vec3,
    rot: Quat,
    prev_pos: Vec3,
    prev_rot: Quat,
    lin: Vec3,
    ang: Vec3,
    inv_mass: f32,
    inv_inertia_body: Mat3,
    half: f32,
    radius: f32,
}

impl Body {
    fn iw(&self) -> Mat3 {
        let r = Mat3::from_quat(self.rot);
        r * self.inv_inertia_body * r.transpose()
    }
}

#[derive(Clone, Debug)]
struct Joint {
    a: usize,
    b: usize,
    anchor_a: Vec3,
    anchor_b: Vec3,
    kind: RagdollJoint,
    /// Twist / hinge axis in each body's frame.
    axis_a: Vec3,
    axis_b: Vec3,
    /// Reference vectors perpendicular to the axis, in each body's frame.
    ref_a: Vec3,
    ref_b: Vec3,
    /// Rest relative rotation (child in parent frame).
    rest_rel: Quat,
}

pub struct Ragdoll {
    pub cfg: RagdollConfig,
    mode: RagdollMode,
    names: Vec<String>,
    parents: Vec<Option<usize>>,
    bodies: Vec<Body>,
    joints: Vec<Joint>,
    /// Per-bone motor strength 0..1 (0 = limp).
    motor: Vec<f32>,
    /// Desired world rotation of each bone from the animation.
    target_rot: Vec<Quat>,
    target_pos: Vec<Vec3>,
    cols: Vec<WorldCol>,
    events: Vec<RagdollEvent>,
    still_time: f32,
    settled_sent: bool,
    blend: f32,
}

fn perp(v: Vec3) -> Vec3 {
    let o = if v.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    v.cross(o).normalize_or_zero()
}

impl Ragdoll {
    pub fn from_bones(descs: &[BoneDesc], cfg: RagdollConfig) -> Result<Self, String> {
        if descs.is_empty() || descs.len() > 256 {
            return Err("ragdoll needs 1..=256 bones".into());
        }
        let mut bodies = Vec::with_capacity(descs.len());
        let mut target_rot = Vec::new();
        let mut target_pos = Vec::new();
        for (i, d) in descs.iter().enumerate() {
            if !(d.start.is_finite() && d.end.is_finite() && d.radius.is_finite() && d.radius > 0.0 && d.mass.is_finite() && d.mass > 0.0) {
                return Err(format!("bone {i} has invalid geometry or mass"));
            }
            if let Some(p) = d.parent {
                if p >= i {
                    return Err("bones must be ordered parent-first".into());
                }
            }
            let axis = d.end - d.start;
            let len = axis.length();
            let (rot, half) = if len > 1.0e-4 {
                (Quat::from_rotation_arc(Vec3::Y, axis / len), len * 0.5)
            } else {
                (Quat::IDENTITY, 0.0)
            };
            let r = d.radius;
            let h2 = (half * 2.0) * (half * 2.0);
            let ixx = d.mass * (3.0 * r * r + h2) / 12.0 + d.mass * 0.4 * r * r * 0.0;
            let iyy = 0.5 * d.mass * r * r;
            let inertia = Vec3::new(ixx.max(1.0e-4), iyy.max(1.0e-4), ixx.max(1.0e-4));
            bodies.push(Body {
                pos: (d.start + d.end) * 0.5,
                rot,
                prev_pos: (d.start + d.end) * 0.5,
                prev_rot: rot,
                lin: Vec3::ZERO,
                ang: Vec3::ZERO,
                inv_mass: 1.0 / d.mass,
                inv_inertia_body: Mat3::from_diagonal(Vec3::new(1.0 / inertia.x, 1.0 / inertia.y, 1.0 / inertia.z)),
                half,
                radius: r,
            });
            target_rot.push(rot);
            target_pos.push((d.start + d.end) * 0.5);
        }
        let mut joints = Vec::new();
        for (i, d) in descs.iter().enumerate() {
            let Some(p) = d.parent else { continue };
            let anchor_w = d.start;
            let (pa, pb) = (&bodies[p], &bodies[i]);
            let dir = (d.end - d.start).normalize_or_zero();
            let (axis_w, kind) = match d.joint {
                RagdollJoint::Hinge { axis, min, max } => {
                    let a = axis.normalize_or_zero();
                    (if a == Vec3::ZERO { perp(dir) } else { a }, RagdollJoint::Hinge { axis: a, min, max })
                }
                other => (if dir == Vec3::ZERO { Vec3::Y } else { dir }, other),
            };
            let ref_w = perp(axis_w);
            joints.push(Joint {
                a: p,
                b: i,
                anchor_a: pa.rot.conjugate() * (anchor_w - pa.pos),
                anchor_b: pb.rot.conjugate() * (anchor_w - pb.pos),
                kind,
                axis_a: pa.rot.conjugate() * axis_w,
                axis_b: pb.rot.conjugate() * axis_w,
                ref_a: pa.rot.conjugate() * ref_w,
                ref_b: pb.rot.conjugate() * ref_w,
                rest_rel: pa.rot.conjugate() * pb.rot,
            });
        }
        Ok(Self {
            cfg,
            mode: RagdollMode::Active,
            names: descs.iter().map(|d| d.name.clone()).collect(),
            parents: descs.iter().map(|d| d.parent).collect(),
            motor: vec![0.0; bodies.len()],
            bodies,
            joints,
            target_rot,
            target_pos,
            cols: Vec::with_capacity(32),
            events: Vec::with_capacity(8),
            still_time: 0.0,
            settled_sent: false,
            blend: 1.0,
        })
    }

    /// Build oriented bodies and limited joints from an existing [`RagdollRig`]: the rig's
    /// bindings give hierarchy, bone lengths, radii and masses; joints default to hinges for
    /// knees/elbows and cone-twist elsewhere.
    pub fn from_rig(rig: &RagdollRig, names: &[String], cfg: RagdollConfig) -> Result<Self, String> {
        let mut by_joint = std::collections::BTreeMap::new();
        for b in &rig.bindings {
            by_joint.insert(b.joint_index, *b);
        }
        let mut descs: Vec<BoneDesc> = Vec::new();
        let mut index_of: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
        // Parent-first order: iterate bindings sorted by depth.
        let depth = |mut j: usize| {
            let mut d = 0;
            while let Some(p) = by_joint.get(&j).and_then(|b| b.parent_joint) {
                d += 1;
                j = p;
                if d > 512 {
                    break;
                }
            }
            d
        };
        let mut order: Vec<usize> = by_joint.keys().copied().collect();
        order.sort_by_key(|j| (depth(*j), *j));
        for j in order {
            let b = by_joint[&j];
            let body = rig.solver.bodies.get(b.body_index).ok_or("binding references a missing body")?;
            let mass = if body.inv_mass > 0.0 { 1.0 / body.inv_mass } else { 5.0 };
            let name = names.get(j).cloned().unwrap_or_else(|| format!("bone{j}"));
            let lower = name.to_ascii_lowercase();
            let (start, end, parent) = match b.parent_joint.and_then(|p| index_of.get(&p).copied().map(|i| (p, i))) {
                Some((pj, pi)) => {
                    let pb = by_joint[&pj];
                    let ppos = rig.solver.bodies.get(pb.body_index).map(|x| x.pos).unwrap_or(body.pos);
                    let _ = pi;
                    (ppos, body.pos, Some(index_of[&pj]))
                }
                None => (body.pos - Vec3::Y * 0.05, body.pos + Vec3::Y * 0.05, None),
            };
            let dir = (end - start).normalize_or_zero();
            let joint = if lower.contains("knee") || lower.contains("calf") || lower.contains("elbow") || lower.contains("forearm") {
                RagdollJoint::Hinge { axis: perp(dir), min: -2.4, max: 0.0 }
            } else if lower.contains("head") || lower.contains("neck") {
                RagdollJoint::ConeTwist { swing: 0.6, twist: 0.7 }
            } else {
                RagdollJoint::ConeTwist { swing: 0.9, twist: 0.5 }
            };
            index_of.insert(j, descs.len());
            descs.push(BoneDesc { name, parent, start, end, radius: b.capsule_radius.max(0.02), mass, joint });
        }
        Self::from_bones(&descs, cfg)
    }

    pub fn bone_count(&self) -> usize {
        self.bodies.len()
    }

    pub fn bone_name(&self, i: usize) -> Option<&str> {
        self.names.get(i).map(|s| s.as_str())
    }

    pub fn mode(&self) -> RagdollMode {
        self.mode
    }

    /// 1 when fully simulated, 0 when fully animated; drive the animation blend with it.
    pub fn pose_blend(&self) -> f32 {
        match self.mode {
            RagdollMode::Kinematic => 0.0,
            RagdollMode::Active => 1.0,
            RagdollMode::Recovering { .. } => self.blend,
        }
    }

    pub fn take_events(&mut self) -> Vec<RagdollEvent> {
        std::mem::take(&mut self.events)
    }

    /// World transform of a bone's body (capsule centre, orientation along local Y).
    pub fn bone_transform(&self, i: usize) -> Option<(Vec3, Quat)> {
        self.bodies.get(i).map(|b| (b.pos, b.rot))
    }

    /// Capsule endpoints `(start, end)` and radius for debug drawing / character collision.
    pub fn bone_capsule(&self, i: usize) -> Option<(Vec3, Vec3, f32)> {
        self.bodies.get(i).map(|b| {
            let ax = b.rot * Vec3::Y * b.half;
            (b.pos - ax, b.pos + ax, b.radius)
        })
    }

    /// Set the animated pose (per-bone world transform). In `Kinematic` mode the bodies are
    /// moved to it; in other modes it becomes the motor target.
    pub fn set_animation_pose(&mut self, pose: &[(Vec3, Quat)]) {
        for (i, (p, q)) in pose.iter().enumerate().take(self.bodies.len()) {
            self.target_pos[i] = *p;
            self.target_rot[i] = q.normalize();
            if self.mode == RagdollMode::Kinematic {
                let b = &mut self.bodies[i];
                b.prev_pos = b.pos;
                b.prev_rot = b.rot;
                b.lin = (*p - b.pos) * 60.0;
                b.pos = *p;
                b.rot = q.normalize();
            }
        }
    }

    pub fn set_motor_strength(&mut self, bone: usize, s: f32) {
        if let Some(m) = self.motor.get_mut(bone) {
            *m = s.clamp(0.0, 1.0);
        }
    }

    pub fn set_all_motor_strength(&mut self, s: f32) {
        for m in self.motor.iter_mut() {
            *m = s.clamp(0.0, 1.0);
        }
    }

    /// Switch to simulation, inheriting `velocity` for every bone.
    pub fn activate(&mut self, velocity: Vec3) {
        self.mode = RagdollMode::Active;
        self.blend = 1.0;
        self.still_time = 0.0;
        self.settled_sent = false;
        for b in self.bodies.iter_mut() {
            b.lin = if velocity.is_finite() { velocity } else { Vec3::ZERO };
            b.ang = Vec3::ZERO;
        }
    }

    pub fn set_kinematic(&mut self) {
        self.mode = RagdollMode::Kinematic;
        self.blend = 0.0;
    }

    /// Begin blending back to the animation over `duration` seconds. Motors ramp up so the
    /// body is already close to the animated pose when the blend ends.
    pub fn start_get_up(&mut self, duration: f32) {
        self.mode = RagdollMode::Recovering { elapsed: 0.0, duration: duration.max(0.05) };
        self.blend = 1.0;
    }

    pub fn apply_impulse(&mut self, bone: usize, impulse: Vec3, point: Vec3) {
        if let Some(b) = self.bodies.get_mut(bone) {
            if !impulse.is_finite() {
                return;
            }
            b.lin += impulse * b.inv_mass;
            b.ang += b.iw() * (point - b.pos).cross(impulse);
            if self.mode == RagdollMode::Kinematic {
                self.mode = RagdollMode::Active;
                self.blend = 1.0;
            }
        }
    }

    pub fn center_of_mass(&self) -> Vec3 {
        let mut c = Vec3::ZERO;
        let mut m = 0.0;
        for b in &self.bodies {
            let w = 1.0 / b.inv_mass;
            c += b.pos * w;
            m += w;
        }
        c / m
    }

    pub fn max_speed(&self) -> f32 {
        self.bodies.iter().map(|b| b.lin.length()).fold(0.0, f32::max)
    }

    /// Angle (radians) of a hinge or the swing of a cone-twist joint above bone `child`'s
    /// parent, for tests and UI.
    pub fn joint_angles(&self, child: usize) -> Option<(f32, f32)> {
        let j = self.joints.iter().find(|j| j.b == child)?;
        let (a, b) = (&self.bodies[j.a], &self.bodies[j.b]);
        let (xa, xb) = (a.rot * j.axis_a, b.rot * j.axis_b);
        let swing = xa.dot(xb).clamp(-1.0, 1.0).acos();
        let (ra, rb) = (a.rot * j.ref_a, b.rot * j.ref_b);
        let twist = signed_angle(xa, ra, rb);
        Some((swing, twist))
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        for b in &self.bodies {
            h.vec3(b.pos);
            h.quat(b.rot);
            h.vec3(b.lin);
        }
    }

    pub fn step(&mut self, dt: f32, gravity: Vec3, world: &[ParryBody], fields: &dyn Fn(Vec3) -> FieldSample) {
        if !(dt.is_finite() && dt > 0.0) || self.mode == RagdollMode::Kinematic {
            return;
        }
        let cfg = self.cfg;
        let sub = cfg.substeps.clamp(1, 40);
        let h = dt / sub as f32;
        // Recovery progress and motor ramp.
        let mut motor_scale = 1.0;
        if let RagdollMode::Recovering { elapsed, duration } = self.mode {
            let e = elapsed + dt;
            let t = (e / duration).clamp(0.0, 1.0);
            self.blend = 1.0 - t;
            motor_scale = 0.3 + 0.7 * t;
            if e >= duration {
                self.mode = RagdollMode::Kinematic;
                self.blend = 0.0;
                self.events.push(RagdollEvent::GetUpFinished);
                return;
            }
            self.mode = RagdollMode::Recovering { elapsed: e, duration };
        }
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for b in &self.bodies {
            lo = lo.min(b.pos);
            hi = hi.max(b.pos);
        }
        worldcol::gather(world, lo, hi, 1.5, &mut self.cols);
        let accel: Vec<Vec3> = self
            .bodies
            .iter()
            .map(|b| {
                let s = fields(b.pos);
                s.accel + s.delta_v / dt + (s.wind - b.lin) * (if s.wind != Vec3::ZERO { 0.5 } else { 0.0 })
            })
            .collect();
        let g = gravity * cfg.gravity_scale;
        for _ in 0..sub {
            for (i, b) in self.bodies.iter_mut().enumerate() {
                b.prev_pos = b.pos;
                b.prev_rot = b.rot;
                b.lin += (g + accel[i]) * h;
                b.lin *= (1.0 - cfg.linear_damping * h).max(0.0);
                b.ang *= (1.0 - cfg.angular_damping * h).max(0.0);
                b.pos += b.lin * h;
                b.rot = rot_delta(b.rot, b.ang * h);
            }
            for _ in 0..3 {
                for ji in 0..self.joints.len() {
                    self.solve_joint(ji);
                }
                self.solve_motors(h, motor_scale);
            }
            self.collide_world(world);
            if cfg.self_collision {
                self.collide_self();
            }
            for b in self.bodies.iter_mut() {
                b.lin = (b.pos - b.prev_pos) / h;
                let mut dq = b.rot * b.prev_rot.conjugate();
                if dq.w < 0.0 {
                    dq = -dq;
                }
                b.ang = Vec3::new(dq.x, dq.y, dq.z) * (2.0 / h);
                if b.lin.length() > 60.0 {
                    b.lin *= 60.0 / b.lin.length();
                }
                if b.ang.length() > 50.0 {
                    b.ang *= 50.0 / b.ang.length();
                }
            }
            // Joint damping: remove a fraction of relative angular velocity.
            for ji in 0..self.joints.len() {
                let (a, b) = (self.joints[ji].a, self.joints[ji].b);
                let rel = self.bodies[b].ang - self.bodies[a].ang;
                let k = (cfg.joint_damping * h).min(0.5);
                let (wa, wb) = (self.bodies[a].inv_mass, self.bodies[b].inv_mass);
                let tot = wa + wb;
                self.bodies[b].ang -= rel * k * (wa / tot);
                self.bodies[a].ang += rel * k * (wb / tot);
            }
        }
        // Settling detection.
        if self.mode == RagdollMode::Active {
            if self.max_speed() < cfg.settle_speed {
                self.still_time += dt;
                if self.still_time >= cfg.settle_time && !self.settled_sent {
                    self.settled_sent = true;
                    self.events.push(RagdollEvent::Settled);
                }
            } else {
                self.still_time = 0.0;
                self.settled_sent = false;
            }
        }
    }

    fn apply_pos(&mut self, bi: usize, point: Vec3, dir: Vec3, lam: f32) {
        let b = &mut self.bodies[bi];
        b.pos += dir * (lam * b.inv_mass);
        let dth = b.iw() * (point - b.pos).cross(dir * lam);
        b.rot = rot_delta(b.rot, dth);
    }

    fn gen_inv_mass(&self, bi: usize, point: Vec3, n: Vec3) -> f32 {
        let b = &self.bodies[bi];
        let rxn = (point - b.pos).cross(n);
        b.inv_mass + rxn.dot(b.iw() * rxn)
    }

    /// Rotate A by `+corr` weighted and B by `-corr` (rotation vectors, scaled by `scale`).
    fn apply_ang_pair(&mut self, a: usize, b: usize, corr: Vec3, alpha: f32) {
        let theta = corr.length();
        if theta < 1.0e-9 {
            return;
        }
        let n = corr / theta;
        let wa = n.dot(self.bodies[a].iw() * n);
        let wb = n.dot(self.bodies[b].iw() * n);
        let w = wa + wb + alpha;
        if w <= 0.0 {
            return;
        }
        let lam = theta / w;
        let da = self.bodies[a].iw() * (n * lam);
        let db = self.bodies[b].iw() * (n * lam);
        self.bodies[a].rot = rot_delta(self.bodies[a].rot, da);
        self.bodies[b].rot = rot_delta(self.bodies[b].rot, -db);
    }

    fn solve_joint(&mut self, ji: usize) {
        let j = self.joints[ji].clone();
        // Position: anchors coincide.
        let (pa, pb) = {
            let (a, b) = (&self.bodies[j.a], &self.bodies[j.b]);
            (a.pos + a.rot * j.anchor_a, b.pos + b.rot * j.anchor_b)
        };
        let d = pb - pa;
        let len = d.length();
        if len > 1.0e-7 {
            let n = d / len;
            let w = self.gen_inv_mass(j.a, pa, n) + self.gen_inv_mass(j.b, pb, n);
            if w > 0.0 {
                let lam = len / w;
                self.apply_pos(j.a, pa, n, lam);
                self.apply_pos(j.b, pb, n, -lam);
            }
        }
        match j.kind {
            RagdollJoint::Ball => {}
            RagdollJoint::Fixed => {
                let (ra, rb) = (self.bodies[j.a].rot, self.bodies[j.b].rot);
                // Drive the relative rotation to rest.
                let want = ra * j.rest_rel;
                let mut dq = want * rb.conjugate();
                if dq.w < 0.0 {
                    dq = -dq;
                }
                let e = Vec3::new(dq.x, dq.y, dq.z) * 2.0;
                self.apply_ang_pair(j.a, j.b, -e, 0.0);
            }
            RagdollJoint::Hinge { min, max, .. } => {
                let (xa, xb) = (self.bodies[j.a].rot * j.axis_a, self.bodies[j.b].rot * j.axis_b);
                self.apply_ang_pair(j.a, j.b, xa.cross(xb), 0.0);
                let (xa, ra, rb) = (
                    self.bodies[j.a].rot * j.axis_a,
                    self.bodies[j.a].rot * j.ref_a,
                    self.bodies[j.b].rot * j.ref_b,
                );
                if let Some(c) = limit_angle(xa, ra, rb, min, max) {
                    self.apply_ang_pair(j.a, j.b, c, 0.0);
                }
            }
            RagdollJoint::ConeTwist { swing, twist } => {
                let (xa, xb) = (self.bodies[j.a].rot * j.axis_a, self.bodies[j.b].rot * j.axis_b);
                let cosang = xa.dot(xb).clamp(-1.0, 1.0);
                let ang = cosang.acos();
                if ang > swing {
                    let n = xa.cross(xb).normalize_or_zero();
                    if n != Vec3::ZERO {
                        let target = Quat::from_axis_angle(n, swing) * xa;
                        self.apply_ang_pair(j.a, j.b, target.cross(xb), 0.0);
                    }
                }
                let (xa, ra, rb) = (
                    self.bodies[j.a].rot * j.axis_a,
                    self.bodies[j.a].rot * j.ref_a,
                    self.bodies[j.b].rot * j.ref_b,
                );
                // Project the child reference onto the plane perpendicular to the parent axis
                // so twist is measured independently of swing.
                let rb_p = (rb - xa * rb.dot(xa)).normalize_or_zero();
                if rb_p != Vec3::ZERO {
                    if let Some(c) = limit_angle(xa, ra, rb_p, -twist, twist) {
                        self.apply_ang_pair(j.a, j.b, c, 0.0);
                    }
                }
            }
        }
    }

    fn solve_motors(&mut self, h: f32, scale: f32) {
        for ji in 0..self.joints.len() {
            let (a, b) = (self.joints[ji].a, self.joints[ji].b);
            let s = self.motor[b] * scale;
            if s <= 1.0e-4 {
                continue;
            }
            let rel_target = self.target_rot[a].conjugate() * self.target_rot[b];
            let want = self.bodies[a].rot * rel_target;
            let mut dq = want * self.bodies[b].rot.conjugate();
            if dq.w < 0.0 {
                dq = -dq;
            }
            let e = Vec3::new(dq.x, dq.y, dq.z) * 2.0;
            let alpha = ((1.0 - s.min(1.0)) / (s + 1.0e-3)) * 0.5 / (h * h) * 1.0e-3;
            self.apply_ang_pair(a, b, -e, alpha);
        }
    }

    fn collide_world(&mut self, world: &[ParryBody]) {
        let mu = self.cfg.friction;
        for bi in 0..self.bodies.len() {
            let (half, radius) = (self.bodies[bi].half, self.bodies[bi].radius);
            for s in [-1.0f32, 0.0, 1.0] {
                if half < 1.0e-4 && s != 0.0 {
                    continue;
                }
                let local = Vec3::new(0.0, s * half, 0.0);
                for ci in 0..self.cols.len() {
                    let (p, prev_p) = {
                        let b = &self.bodies[bi];
                        (b.pos + b.rot * local, b.prev_pos + b.prev_rot * local)
                    };
                    let Some((n, depth)) = worldcol::contact(&self.cols[ci], world, p, radius) else { continue };
                    let w = self.gen_inv_mass(bi, p, n);
                    if w <= 0.0 {
                        continue;
                    }
                    self.apply_pos(bi, p, n, depth / w);
                    // Friction on slip.
                    let p2 = {
                        let b = &self.bodies[bi];
                        b.pos + b.rot * local
                    };
                    let slip = p2 - prev_p;
                    let tang = slip - n * slip.dot(n);
                    let tl = tang.length();
                    if tl > 1.0e-8 {
                        let dir = -tang / tl;
                        let corr = tl.min(mu * depth);
                        let wt = self.gen_inv_mass(bi, p2, dir);
                        if wt > 0.0 {
                            self.apply_pos(bi, p2, dir, corr / wt);
                        }
                    }
                }
            }
        }
    }

    fn collide_self(&mut self) {
        let n = self.bodies.len();
        for i in 0..n {
            for j in (i + 1)..n {
                // Adjacent bones overlap by design.
                if self.parents[j] == Some(i) || self.parents[i] == Some(j) || self.parents[i] == self.parents[j] && self.parents[i].is_some() {
                    continue;
                }
                let (bi, bj) = (&self.bodies[i], &self.bodies[j]);
                if bi.pos.distance(bj.pos) > bi.half + bj.half + bi.radius + bj.radius {
                    continue;
                }
                // Closest points between the two segments, then a sphere-sphere push.
                let (a0, a1) = (bi.pos - bi.rot * Vec3::Y * bi.half, bi.pos + bi.rot * Vec3::Y * bi.half);
                let (b0, b1) = (bj.pos - bj.rot * Vec3::Y * bj.half, bj.pos + bj.rot * Vec3::Y * bj.half);
                let (pa, pb) = closest_segment_points(a0, a1, b0, b1);
                let d = pa - pb;
                let l = d.length();
                let rr = bi.radius + bj.radius;
                if l >= rr || l < 1.0e-8 {
                    continue;
                }
                let nrm = d / l;
                let w = self.gen_inv_mass(i, pa, nrm) + self.gen_inv_mass(j, pb, nrm);
                if w <= 0.0 {
                    continue;
                }
                let lam = (rr - l) / w;
                self.apply_pos(i, pa, nrm, lam);
                self.apply_pos(j, pb, nrm, -lam);
            }
        }
    }
}

fn signed_angle(n: Vec3, a: Vec3, b: Vec3) -> f32 {
    n.dot(a.cross(b)).atan2(a.dot(b))
}

/// Müller-style angle limit: `a` on body A, `b` on body B (both perpendicular to `n`).
/// Returns the pair correction (`A += corr`, `B -= corr`) pulling the angle back in range.
fn limit_angle(n: Vec3, a: Vec3, b: Vec3, lo: f32, hi: f32) -> Option<Vec3> {
    let phi = signed_angle(n, a, b);
    if phi >= lo && phi <= hi {
        return None;
    }
    let clamped = phi.clamp(lo, hi);
    let target_b = Quat::from_axis_angle(n, clamped) * a;
    Some(target_b.cross(b))
}

pub(super) fn closest_segment_points(a0: Vec3, a1: Vec3, b0: Vec3, b1: Vec3) -> (Vec3, Vec3) {
    let d1 = a1 - a0;
    let d2 = b1 - b0;
    let r = a0 - b0;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    let (mut s, mut t);
    if a <= 1.0e-12 && e <= 1.0e-12 {
        return (a0, b0);
    }
    if a <= 1.0e-12 {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let c = d1.dot(r);
        if e <= 1.0e-12 {
            t = 0.0;
            s = (-c / a).clamp(0.0, 1.0);
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            s = if denom > 1.0e-12 { ((b * f - c * e) / denom).clamp(0.0, 1.0) } else { 0.0 };
            t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
        }
    }
    (a0 + d1 * s, b0 + d2 * t)
}
