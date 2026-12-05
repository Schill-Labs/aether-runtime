//! Debris bodies of a [`ChaosScene`](super::ChaosScene): chunks of destructibles and free
//! props, simulated by the [`RigidWorld`] solver. This module owns the destruction-specific
//! per-body data (owning destructible, leaf list, fade-out) and mirrors the host
//! [`ParryPhysicsWorld`](crate::physics_parry::ParryPhysicsWorld) colliders into the solver.

use super::pool::{Handle, PoolFull, StateHasher};
use super::solver::{BodyDesc, BodyKind, MassSpec, RigidWorld, Shape, SolverConfig};
use crate::physics_parry::{ParryBody, ParryColliderKind};
use glam::{Mat3, Quat, Vec3};

pub const NONE: u32 = u32::MAX;

/// Tag in `RigidWorld` user data marking a mirrored host-world collider.
const WORLD_TAG: u64 = 1 << 63;

#[derive(Clone, Copy, Debug)]
pub struct RigidConfig {
    pub substeps: u32,
    /// Relax (unbiased) passes per substep. Debris uses fewer than the solver default (3):
    /// tall precise stacks are rare in rubble and each pass costs a full constraint sweep.
    pub relax_iterations: u32,
    pub gravity: Vec3,
    pub sleep_lin: f32,
    pub sleep_ang: f32,
    pub sleep_time: f32,
    pub remove_after_sleep: f32,
    pub fade_time: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub max_speed: f32,
    pub restitution_threshold: f32,
    pub max_world_dv: f32,
}

impl Default for RigidConfig {
    fn default() -> Self {
        Self {
            substeps: 4,
            relax_iterations: 1,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            sleep_lin: 0.15,
            sleep_ang: 0.25,
            sleep_time: 0.5,
            remove_after_sleep: 8.0,
            fade_time: 1.0,
            linear_damping: 0.05,
            angular_damping: 0.15,
            max_speed: 60.0,
            restitution_threshold: 1.0,
            max_world_dv: 20.0,
        }
    }
}

impl RigidConfig {
    pub fn solver(&self) -> SolverConfig {
        SolverConfig {
            gravity: self.gravity,
            substeps: self.substeps.max(1),
            relax_iterations: self.relax_iterations,
            sleep_linear: self.sleep_lin,
            sleep_angular: self.sleep_ang,
            time_to_sleep: self.sleep_time,
            max_linear_speed: self.max_speed,
            restitution_threshold: self.restitution_threshold,
            ..SolverConfig::default()
        }
    }
}

/// Destruction data attached to one debris body.
#[derive(Clone, Copy, Debug)]
pub struct DebrisMeta {
    pub dest: Handle,
    pub head_leaf: u32,
    pub leaf_count: u32,
    pub level: u8,
    pub material: u8,
    pub break_speed: f32,
    pub fade: f32,
    pub fading: bool,
    pub asleep_for: f32,
    pub age: f32,
}

impl Default for DebrisMeta {
    fn default() -> Self {
        Self {
            dest: Handle::INVALID,
            head_leaf: NONE,
            leaf_count: 1,
            level: 0,
            material: 0,
            break_speed: f32::MAX,
            fade: 1.0,
            fading: false,
            asleep_for: 0.0,
            age: 0.0,
        }
    }
}

/// Read-only snapshot of a debris body.
#[derive(Clone, Copy, Debug)]
pub struct DebrisView {
    pub pos: Vec3,
    pub rot: Quat,
    pub lin_vel: Vec3,
    pub ang_vel: Vec3,
    pub mass: f32,
    pub sleeping: bool,
    /// Largest contact approach speed during the last step (m/s).
    pub impact_speed: f32,
    pub meta: DebrisMeta,
}

/// Per-step impact on an attached destructible piece, converted to bond damage afterwards.
#[derive(Clone, Copy, Debug)]
pub struct Impact {
    pub dest: Handle,
    pub leaf: u32,
    pub point: Vec3,
    pub impulse: f32,
}

/// A host-world collider the solver has no native shape for (meshes, hulls, heightfields);
/// collided through parry point projection by the scene's contact source.
#[derive(Clone, Copy, Debug)]
pub struct FallbackCollider {
    pub index: u32,
    pub min: Vec3,
    pub max: Vec3,
    pub friction: f32,
    pub restitution: f32,
}

#[derive(Clone, Copy, Debug)]
struct Mirror {
    id: u32,
    handle: Handle,
    pos: Vec3,
    seen: bool,
}

pub struct DebrisBodies {
    pub cfg: RigidConfig,
    pub world: RigidWorld,
    meta: Vec<DebrisMeta>,
    debris_count: usize,
    mirrors: Vec<Mirror>,
    pub fallback: Vec<FallbackCollider>,
    /// Host-world body index of each mirrored solver body slot (for reaction impulses).
    world_index: Vec<u32>,
    pub impacts: Vec<Impact>,
    pub world_dv: Vec<Vec3>,
    pub impacts_dropped: u32,
    max_impacts: usize,
}

impl DebrisBodies {
    pub fn new(capacity: usize, cfg: &RigidConfig) -> Self {
        // Extra slots for mirrored world colliders.
        let cap = capacity + 256;
        Self {
            cfg: *cfg,
            world: RigidWorld::new(cap, cfg.solver()),
            meta: vec![DebrisMeta::default(); cap],
            debris_count: 0,
            mirrors: Vec::with_capacity(256),
            fallback: Vec::with_capacity(64),
            world_index: vec![NONE; cap],
            impacts: Vec::with_capacity(4096),
            world_dv: Vec::new(),
            impacts_dropped: 0,
            max_impacts: 4096,
        }
    }

    /// Debris bodies (mirrored world colliders excluded).
    pub fn len(&self) -> usize {
        self.debris_count
    }

    pub fn is_empty(&self) -> bool {
        self.debris_count == 0
    }

    pub fn capacity(&self) -> usize {
        self.world.capacity() - 256
    }

    #[inline]
    fn is_debris(&self, i: usize) -> bool {
        self.world.bodies.user[i] & WORLD_TAG == 0
    }

    pub fn spawn(&mut self, desc: &BodyDesc, meta: DebrisMeta) -> Result<Handle, PoolFull> {
        if self.debris_count >= self.capacity() {
            return Err(PoolFull { capacity: self.capacity() });
        }
        let h = self.world.add_body(&BodyDesc { user: 0, ..*desc })?;
        self.meta[h.index as usize] = meta;
        self.world_index[h.index as usize] = NONE;
        self.debris_count += 1;
        Ok(h)
    }

    /// Box debris body from mass properties (proxy box `half` at `box_center` from the COM).
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_box(
        &mut self,
        pos: Vec3,
        rot: Quat,
        lin_vel: Vec3,
        ang_vel: Vec3,
        mass: f32,
        inertia: Mat3,
        box_center: Vec3,
        half: Vec3,
        friction: f32,
        restitution: f32,
        meta: DebrisMeta,
    ) -> Result<Handle, PoolFull> {
        let desc = BodyDesc {
            kind: BodyKind::Dynamic,
            position: pos,
            rotation: rot,
            linear_velocity: lin_vel,
            angular_velocity: ang_vel,
            shape: Shape::Box { half: half.max(Vec3::splat(1.0e-3)) },
            shape_offset: box_center,
            mass: MassSpec::Explicit { mass, inertia },
            friction,
            restitution,
            linear_damping: self.cfg.linear_damping,
            angular_damping: self.cfg.angular_damping,
            gravity_scale: 1.0,
            user: 0,
        };
        self.spawn(&desc, meta)
    }

    pub fn remove(&mut self, h: Handle) -> Option<DebrisMeta> {
        let i = self.world.index_of(h)?;
        if !self.is_debris(i) {
            return None;
        }
        self.world.remove_body(h);
        self.debris_count -= 1;
        Some(self.meta[i])
    }

    pub fn contains(&self, h: Handle) -> bool {
        self.world.index_of(h).is_some_and(|i| self.is_debris(i))
    }

    fn view(&self, i: usize) -> DebrisView {
        let b = &self.world.bodies;
        DebrisView {
            pos: b.pos[i],
            rot: b.rot[i],
            lin_vel: b.lin_vel[i],
            ang_vel: b.ang_vel[i],
            mass: b.mass[i],
            sleeping: !b.is_awake(i),
            impact_speed: b.impact_speed[i],
            meta: self.meta[i],
        }
    }

    pub fn get(&self, h: Handle) -> Option<DebrisView> {
        let i = self.world.index_of(h)?;
        self.is_debris(i).then(|| self.view(i))
    }

    pub fn meta_mut(&mut self, h: Handle) -> Option<&mut DebrisMeta> {
        let i = self.world.index_of(h)?;
        if self.is_debris(i) {
            Some(&mut self.meta[i])
        } else {
            None
        }
    }

    /// Debris bodies in slot order (deterministic).
    pub fn iter(&self) -> impl Iterator<Item = (Handle, DebrisView)> + '_ {
        self.world
            .bodies
            .live_indices()
            .filter(move |&i| self.is_debris(i))
            .map(move |i| (self.world.bodies.handle_at(i).expect("live"), self.view(i)))
    }

    pub fn set_velocity(&mut self, h: Handle, lin: Vec3, ang: Vec3) {
        self.world.set_velocity(h, lin, ang);
    }

    pub fn awake_count(&self) -> usize {
        let b = &self.world.bodies;
        b.awake_list().iter().filter(|&&i| self.is_debris(i as usize) && b.is_dynamic(i as usize)).count()
    }

    pub fn sleeping_count(&self) -> usize {
        self.debris_count - self.awake_count()
    }

    /// Add `dv(pos, vel)` to the velocity of every awake debris body (fields, wind).
    pub fn add_velocity(&mut self, dt: f32, accel_at: &dyn Fn(Vec3, Vec3) -> Vec3) {
        let n = self.world.bodies.awake_list().len();
        for k in 0..n {
            let i = self.world.bodies.awake_list()[k] as usize;
            if !self.is_debris(i) || !self.world.bodies.is_dynamic(i) {
                continue;
            }
            let b = &mut self.world.bodies;
            let a = accel_at(b.pos[i], b.lin_vel[i]);
            if a != Vec3::ZERO {
                b.lin_vel[i] += a * dt;
            }
        }
    }

    /// Mirror the solid host-world colliders into the solver: planes, boxes and spheres become
    /// static (or kinematic, for dynamic world bodies) solver bodies; other shapes are listed
    /// in [`Self::fallback`] for point-projection contacts.
    pub fn sync_world(&mut self, bodies: &[ParryBody]) {
        for m in &mut self.mirrors {
            m.seen = false;
        }
        self.fallback.clear();
        for (wi, wb) in bodies.iter().enumerate() {
            if !wb.solid || wb.label == "chaos_proxy" {
                continue;
            }
            let pos = Vec3::from_array(wb.position);
            let shape = match &wb.kind {
                ParryColliderKind::Plane { normal, offset } => {
                    Some((Shape::Plane { normal: Vec3::from_array(*normal).normalize_or_zero(), offset: *offset }, Vec3::ZERO))
                }
                ParryColliderKind::Box { half_extents } => Some((Shape::Box { half: Vec3::from_array(*half_extents) }, pos)),
                ParryColliderKind::Sphere { radius } => Some((Shape::Sphere { radius: *radius }, pos)),
                _ => None,
            };
            let Some((shape, at)) = shape else {
                if self.fallback.len() < self.fallback.capacity() {
                    let p = parry3d::math::Pose::translation(pos.x, pos.y, pos.z);
                    let aabb = wb.shape.compute_aabb(&p);
                    self.fallback.push(FallbackCollider {
                        index: wi as u32,
                        min: Vec3::new(aabb.mins.x, aabb.mins.y, aabb.mins.z),
                        max: Vec3::new(aabb.maxs.x, aabb.maxs.y, aabb.maxs.z),
                        friction: wb.friction,
                        restitution: wb.restitution,
                    });
                }
                continue;
            };
            let moving = wb.dynamic && wb.inv_mass > 0.0;
            if let Some(m) = self.mirrors.iter_mut().find(|m| m.id == wb.id) {
                m.seen = true;
                if let Some(i) = self.world.index_of(m.handle) {
                    self.world_index[i] = wi as u32;
                    if m.pos != at {
                        m.pos = at;
                        self.world.set_transform(m.handle, at, Quat::IDENTITY);
                    }
                    if moving {
                        self.world.bodies.lin_vel[i] = Vec3::from_array(wb.velocity);
                    }
                }
                continue;
            }
            if shape.validate().is_err() {
                continue;
            }
            let desc = BodyDesc {
                kind: if moving { BodyKind::Kinematic } else { BodyKind::Static },
                position: at,
                linear_velocity: if moving { Vec3::from_array(wb.velocity) } else { Vec3::ZERO },
                shape,
                friction: wb.friction.max(0.0),
                restitution: wb.restitution.clamp(0.0, 1.0),
                user: WORLD_TAG | wb.id as u64,
                ..Default::default()
            };
            if let Ok(h) = self.world.add_body(&desc) {
                self.world_index[h.index as usize] = wi as u32;
                self.mirrors.push(Mirror { id: wb.id, handle: h, pos: at, seen: true });
            }
        }
        let mut k = 0;
        while k < self.mirrors.len() {
            if self.mirrors[k].seen {
                k += 1;
            } else {
                let h = self.mirrors[k].handle;
                self.world.remove_body(h);
                self.mirrors.remove(k);
            }
        }
        if self.world_dv.len() < bodies.len() {
            self.world_dv.resize(bodies.len(), Vec3::ZERO);
        }
        for v in self.world_dv.iter_mut() {
            *v = Vec3::ZERO;
        }
    }

    /// Age, sleep time and fade-out of debris bodies after a solver step.
    pub fn update_meta(&mut self, dt: f32) {
        let cfg = self.cfg;
        let b = &self.world.bodies;
        for i in 0..b.capacity() {
            if !b.is_alive(i) || b.user[i] & WORLD_TAG != 0 {
                continue;
            }
            let m = &mut self.meta[i];
            m.age += dt;
            if b.is_awake(i) {
                m.asleep_for = 0.0;
            } else {
                m.asleep_for += dt;
                if m.asleep_for >= cfg.remove_after_sleep {
                    m.fading = true;
                }
            }
            if m.fading {
                m.fade -= dt / cfg.fade_time.max(1.0e-3);
            }
        }
    }

    pub fn push_impact(&mut self, im: Impact) {
        if self.impacts.len() < self.max_impacts {
            self.impacts.push(im);
        } else {
            self.impacts_dropped += 1;
        }
    }

    /// Reaction velocity changes on dynamic host-world bodies from the last step's contacts.
    pub fn collect_world_reactions(&mut self, bodies: &[ParryBody], substeps: u32) {
        let w = &self.world;
        for c in w.contacts() {
            if !c.touching() {
                continue;
            }
            for (side, other) in [(c.a, c.b), (c.b, c.a)] {
                let (s, o) = (side as usize, other as usize);
                if w.bodies.user[s] & WORLD_TAG == 0 || w.bodies.user[o] & WORLD_TAG != 0 {
                    continue;
                }
                let wi = self.world_index[s];
                if wi == NONE || wi as usize >= bodies.len() {
                    continue;
                }
                let wb = &bodies[wi as usize];
                if !wb.dynamic || wb.inv_mass <= 0.0 {
                    continue;
                }
                let total: f32 = c.manifold.points().iter().map(|p| p.normal_impulse).sum::<f32>() * substeps as f32;
                // Normal points a -> b; the world body is pushed away from the debris body.
                let dir = if side == c.b { c.manifold.normal } else { -c.manifold.normal };
                self.world_dv[wi as usize] += dir * total * wb.inv_mass;
            }
        }
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        for (bh, v) in self.iter() {
            h.u32(bh.index);
            h.vec3(v.pos);
            h.quat(v.rot);
            h.vec3(v.lin_vel);
            h.vec3(v.ang_vel);
            h.u8(v.sleeping as u8);
            h.u32(v.meta.leaf_count);
        }
    }
}
