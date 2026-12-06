//! `ChaosScene`: owns destructibles (and later cloth, soft bodies, ragdolls, fields) and
//! steps them against a [`ParryPhysicsWorld`] with a fixed, deterministic timestep.

use super::cloth::Cloth;
use super::ragdoll::Ragdoll;
use super::fields::MASK_RAGDOLL;
use super::soft::SoftBody;
use super::fields::MASK_SOFT;
use super::fields::{sample_fields, Field, FieldFalloff, FieldShape, MASK_CLOTH, MASK_DEBRIS, MASK_WORLD, MASK_DESTRUCT, FieldKind};
use super::destruct::{DamageSpec, Destructible, DestructStats, DestructibleConfig, StepBudget};
use super::fracture::FractureAsset;
use super::material::MaterialPreset;
use super::pool::{Handle, Pool, PoolFull, StateHasher};
use super::debris::{DebrisBodies, DebrisMeta, FallbackCollider, Impact, RigidConfig};
use super::solver::{Bodies, ContactSource, ExtPoint, Shape, PLANE_BIT};
use crate::physics_parry::{ParryBody, ParryPhysicsWorld};
use glam::{Quat, Vec3};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChaosEvent {
    /// A chunk or piece detached into a rigid body.
    Break { dest: Handle, leaves: u32, pos: [f32; 3], impulse: f32, material: MaterialPreset },
    /// One bond failed (fine-grained crack event for audio / decals).
    BondBroken { dest: Handle, bond: u32, pos: [f32; 3], impulse: f32, material: MaterialPreset },
    /// A group of pieces lost its connection to every anchor.
    Collapse { dest: Handle, leaves: u32, pos: [f32; 3], material: MaterialPreset },
    BodyRemoved { count: u32 },
}

/// A fragment too small to simulate as a body, handed to the particle callback.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DebrisParticle {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub volume: f32,
    pub mass: f32,
    pub material: MaterialPreset,
}

/// Event / particle buffers with fixed capacity (no growth in the step).
pub struct Sinks {
    pub events: Vec<ChaosEvent>,
    pub particles: Vec<DebrisParticle>,
    pub events_dropped: u32,
    pub particles_dropped: u32,
}

impl Sinks {
    fn new(max_events: usize, max_particles: usize) -> Self {
        Self {
            events: Vec::with_capacity(max_events),
            particles: Vec::with_capacity(max_particles),
            events_dropped: 0,
            particles_dropped: 0,
        }
    }

    pub fn push_event(&mut self, e: ChaosEvent) {
        if self.events.len() < self.events.capacity() {
            self.events.push(e);
        } else {
            self.events_dropped += 1;
        }
    }

    pub fn push_particle(&mut self, p: DebrisParticle) {
        if self.particles.len() < self.particles.capacity() {
            self.particles.push(p);
        } else {
            self.particles_dropped += 1;
        }
    }
}

#[derive(Clone, Debug)]
pub struct ChaosConfig {
    pub fixed_dt: f32,
    pub max_catchup_steps: u32,
    pub max_destructibles: usize,
    pub max_cloths: usize,
    pub max_soft_bodies: usize,
    pub max_ragdolls: usize,
    pub max_fields: usize,
    /// Pool size for rigid debris/chunk bodies (sleeping bodies count).
    pub max_bodies: usize,
    /// New bodies stop spawning (the fall queue waits) while this many are awake.
    pub max_active_bodies: usize,
    /// Capacity hint for the persistent contact-pair cache.
    pub max_pairs: usize,
    pub max_breaks_per_step: u32,
    pub max_spawns_per_step: u32,
    pub max_events: usize,
    pub max_particles_per_step: usize,
    pub rigid: RigidConfig,
    pub world_proxy_period: u32,
    /// Drag rate (1/s) pulling debris velocity toward the local wind.
    pub debris_wind_coupling: f32,
}

impl Default for ChaosConfig {
    fn default() -> Self {
        Self {
            fixed_dt: 1.0 / 60.0,
            max_catchup_steps: 4,
            max_destructibles: 16,
            max_cloths: 16,
            max_soft_bodies: 16,
            max_ragdolls: 32,
            max_fields: 64,
            debris_wind_coupling: 0.35,
            max_bodies: 8192,
            max_active_bodies: 3072,
            max_pairs: 1 << 18,
            max_breaks_per_step: 2048,
            max_spawns_per_step: 512,
            max_events: 4096,
            max_particles_per_step: 4096,
            rigid: RigidConfig::default(),
            world_proxy_period: 10,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChaosError {
    PoolFull(usize),
    Invalid(String),
    UnknownHandle,
}

impl std::fmt::Display for ChaosError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PoolFull(c) => write!(f, "pool full (capacity {c})"),
            Self::Invalid(s) => write!(f, "invalid: {s}"),
            Self::UnknownHandle => write!(f, "unknown or stale handle"),
        }
    }
}

impl std::error::Error for ChaosError {}

impl From<PoolFull> for ChaosError {
    fn from(p: PoolFull) -> Self {
        Self::PoolFull(p.capacity)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ChaosStats {
    pub steps: u64,
    pub destructibles: u32,
    pub bodies: u32,
    pub bodies_awake: u32,
    pub bodies_sleeping: u32,
    pub contacts: u32,
    pub pairs: u32,
    pub pairs_dropped: u32,
    pub impacts_dropped: u32,
    pub breaks_last_step: u32,
    pub bodies_spawned_last_step: u32,
    pub pending_breaks: u32,
    pub pending_falls: u32,
    pub leaves_attached: u32,
    pub leaves_in_bodies: u32,
    pub leaves_removed: u32,
    pub particles_emitted_last_step: u32,
    pub events_dropped: u32,
    pub particles_dropped: u32,
    pub last_step_ms: f32,
}

type ParticleCallback = Box<dyn FnMut(&DebrisParticle) + Send>;

pub struct ChaosScene {
    pub cfg: ChaosConfig,
    pub rigid: DebrisBodies,
    pub destructibles: Pool<Destructible>,
    pub cloths: Pool<Cloth>,
    pub softs: Pool<SoftBody>,
    pub ragdolls: Pool<Ragdoll>,
    pub fields: Pool<Field>,
    sinks: Sinks,
    accumulator: f32,
    step_index: u64,
    stats: ChaosStats,
    particle_cb: Option<ParticleCallback>,
    split_scratch: Vec<Handle>,
    impact_scratch: Vec<Impact>,
    world_push: Vec<(u32, [f32; 3])>,
    particles_this_step: u32,
}

impl ChaosScene {
    pub fn new(cfg: ChaosConfig) -> Self {
        let rigid = DebrisBodies::new(cfg.max_bodies, &cfg.rigid);
        Self {
            destructibles: Pool::with_capacity(cfg.max_destructibles),
            cloths: Pool::with_capacity(cfg.max_cloths),
            softs: Pool::with_capacity(cfg.max_soft_bodies),
            ragdolls: Pool::with_capacity(cfg.max_ragdolls),
            fields: Pool::with_capacity(cfg.max_fields),
            sinks: Sinks::new(cfg.max_events, cfg.max_particles_per_step),
            rigid,
            accumulator: 0.0,
            step_index: 0,
            stats: ChaosStats::default(),
            particle_cb: None,
            split_scratch: Vec::with_capacity(256),
            impact_scratch: Vec::with_capacity(4096),
            world_push: Vec::with_capacity(64),
            particles_this_step: 0,
            cfg,
        }
    }

    pub fn stats(&self) -> ChaosStats {
        self.stats
    }

    pub fn step_index(&self) -> u64 {
        self.step_index
    }

    /// Events from the last [`step`](Self::step) call (cleared at the start of the next).
    pub fn events(&self) -> &[ChaosEvent] {
        &self.sinks.events
    }

    /// Register the receiver for tiny fragments that are not worth a rigid body.
    pub fn set_particle_sink(&mut self, cb: impl FnMut(&DebrisParticle) + Send + 'static) {
        self.particle_cb = Some(Box::new(cb));
    }

    pub fn add_destructible(
        &mut self,
        asset: Arc<FractureAsset>,
        pos: Vec3,
        rot: Quat,
        cfg: DestructibleConfig,
    ) -> Result<Handle, ChaosError> {
        let handle = self.destructibles.next_handle()?;
        let mut d = Destructible::new(asset, handle, pos, rot, cfg).map_err(ChaosError::Invalid)?;
        if d.is_free() {
            d.spawn_free(&mut self.rigid, &mut self.sinks, Vec3::ZERO);
        }
        self.destructibles.alloc(d)?;
        Ok(handle)
    }

    /// Spawn a free box-shaped debris body (props, thrown rubble, benchmark pile).
    pub fn spawn_debris_box(
        &mut self,
        pos: Vec3,
        rot: Quat,
        half: Vec3,
        material: MaterialPreset,
        vel: Vec3,
    ) -> Result<Handle, ChaosError> {
        if !pos.is_finite() || !half.is_finite() || half.min_element() <= 1.0e-3 || !vel.is_finite() {
            return Err(ChaosError::Invalid("debris box needs finite pose and positive half extents".into()));
        }
        let m = material.params();
        let volume = 8.0 * half.x * half.y * half.z;
        let mass = (volume * m.density).max(1.0e-3);
        let k = mass / 3.0;
        let inertia = glam::Mat3::from_diagonal(Vec3::new(
            k * (half.y * half.y + half.z * half.z),
            k * (half.x * half.x + half.z * half.z),
            k * (half.x * half.x + half.y * half.y),
        ));
        let meta = DebrisMeta { material: material.id(), ..Default::default() };
        Ok(self.rigid.spawn_box(
            pos,
            rot.normalize(),
            vel,
            Vec3::ZERO,
            mass,
            inertia,
            Vec3::ZERO,
            half,
            m.friction,
            m.restitution,
            meta,
        )?)
    }

    pub fn add_cloth(&mut self, cloth: Cloth) -> Result<Handle, ChaosError> {
        Ok(self.cloths.alloc(cloth)?)
    }

    pub fn cloth(&self, h: Handle) -> Option<&Cloth> {
        self.cloths.get(h)
    }

    pub fn cloth_mut(&mut self, h: Handle) -> Option<&mut Cloth> {
        self.cloths.get_mut(h)
    }

    pub fn remove_cloth(&mut self, h: Handle) -> bool {
        self.cloths.free(h).is_some()
    }

    pub fn add_soft_body(&mut self, s: SoftBody) -> Result<Handle, ChaosError> {
        Ok(self.softs.alloc(s)?)
    }

    pub fn soft_body(&self, h: Handle) -> Option<&SoftBody> {
        self.softs.get(h)
    }

    pub fn soft_body_mut(&mut self, h: Handle) -> Option<&mut SoftBody> {
        self.softs.get_mut(h)
    }

    pub fn remove_soft_body(&mut self, h: Handle) -> bool {
        self.softs.free(h).is_some()
    }

    pub fn add_ragdoll(&mut self, r: Ragdoll) -> Result<Handle, ChaosError> {
        Ok(self.ragdolls.alloc(r)?)
    }

    pub fn ragdoll(&self, h: Handle) -> Option<&Ragdoll> {
        self.ragdolls.get(h)
    }

    pub fn ragdoll_mut(&mut self, h: Handle) -> Option<&mut Ragdoll> {
        self.ragdolls.get_mut(h)
    }

    pub fn remove_ragdoll(&mut self, h: Handle) -> bool {
        self.ragdolls.free(h).is_some()
    }

    pub fn add_field(&mut self, f: Field) -> Result<Handle, ChaosError> {
        f.validate().map_err(ChaosError::Invalid)?;
        let mut f = f;
        f.age = 0.0;
        Ok(self.fields.alloc(f)?)
    }

    pub fn remove_field(&mut self, h: Handle) -> bool {
        self.fields.free(h).is_some()
    }

    pub fn destructible(&self, h: Handle) -> Option<&Destructible> {
        self.destructibles.get(h)
    }

    pub fn destructible_mut(&mut self, h: Handle) -> Option<&mut Destructible> {
        self.destructibles.get_mut(h)
    }

    pub fn remove_destructible(&mut self, h: Handle, world: &mut ParryPhysicsWorld) -> Result<(), ChaosError> {
        let mut d = self.destructibles.free(h).ok_or(ChaosError::UnknownHandle)?;
        d.release_world_proxy(world);
        let dead: Vec<Handle> = self.rigid.iter().filter(|(_, b)| b.meta.dest == h).map(|(bh, _)| bh).collect();
        for bh in dead {
            self.rigid.remove(bh);
        }
        Ok(())
    }

    pub fn apply_damage(&mut self, h: Handle, spec: &DamageSpec) -> Result<usize, ChaosError> {
        let d = self.destructibles.get_mut(h).ok_or(ChaosError::UnknownHandle)?;
        Ok(d.apply_damage(spec))
    }

    pub fn set_material(&mut self, h: Handle, m: MaterialPreset) -> Result<(), ChaosError> {
        let d = self.destructibles.get_mut(h).ok_or(ChaosError::UnknownHandle)?;
        d.set_material(m);
        Ok(())
    }

    /// Replication: compact broken-bond state of one destructible.
    pub fn encode_destruction(&self, h: Handle) -> Result<Vec<u8>, ChaosError> {
        Ok(self.destructibles.get(h).ok_or(ChaosError::UnknownHandle)?.encode_state())
    }

    pub fn apply_destruction(&mut self, h: Handle, bytes: &[u8]) -> Result<usize, ChaosError> {
        let d = self.destructibles.get_mut(h).ok_or(ChaosError::UnknownHandle)?;
        d.apply_state(bytes, &mut self.sinks).map_err(ChaosError::Invalid)
    }

    /// Deterministic hash of all simulation state.
    pub fn state_hash(&self) -> u64 {
        let mut h = StateHasher::default();
        h.u64(self.step_index);
        for (hd, d) in self.destructibles.iter() {
            h.u32(hd.index);
            d.hash_into(&mut h);
        }
        self.rigid.hash_into(&mut h);
        for (hd, c) in self.cloths.iter() {
            h.u32(hd.index);
            c.hash_into(&mut h);
        }
        for (hd, s) in self.softs.iter() {
            h.u32(hd.index);
            s.hash_into(&mut h);
        }
        for (hd, r) in self.ragdolls.iter() {
            h.u32(hd.index);
            r.hash_into(&mut h);
        }
        h.finish()
    }

    /// Break one bond by id on a destructible (support / collapse authoring and tests).
    pub fn break_bond(&mut self, h: Handle, bond: usize) -> Result<bool, ChaosError> {
        let d = self.destructibles.get_mut(h).ok_or(ChaosError::UnknownHandle)?;
        Ok(d.break_bond_now(bond, &mut self.sinks))
    }

    pub fn destruct_stats(&self, h: Handle) -> Option<DestructStats> {
        self.destructibles.get(h).map(|d| d.stats)
    }

    /// Advance by `dt` seconds using fixed sub-steps; call from the simulation loop *before*
    /// `world.step` so incoming velocities are still pre-collision.
    pub fn step(&mut self, dt: f32, world: &mut ParryPhysicsWorld) -> u32 {
        if !dt.is_finite() || dt <= 0.0 {
            return 0;
        }
        let t0 = std::time::Instant::now();
        self.sinks.events.clear();
        self.sinks.events_dropped = 0;
        self.particles_this_step = 0;
        self.accumulator += dt;
        let mut n = 0;
        while self.accumulator >= self.cfg.fixed_dt && n < self.cfg.max_catchup_steps {
            self.fixed_step(world);
            self.accumulator -= self.cfg.fixed_dt;
            n += 1;
        }
        if n == self.cfg.max_catchup_steps {
            self.accumulator = 0.0;
        }
        self.finish_stats();
        self.stats.last_step_ms = t0.elapsed().as_secs_f32() * 1000.0;
        n
    }

    /// Run exactly one fixed step (benchmarks and tests).
    pub fn step_fixed(&mut self, world: &mut ParryPhysicsWorld) {
        let t0 = std::time::Instant::now();
        self.sinks.events.clear();
        self.sinks.events_dropped = 0;
        self.particles_this_step = 0;
        self.fixed_step(world);
        self.finish_stats();
        self.stats.last_step_ms = t0.elapsed().as_secs_f32() * 1000.0;
    }

    fn fixed_step(&mut self, world: &mut ParryPhysicsWorld) {
        let dt = self.cfg.fixed_dt;
        let time = self.step_index as f32 * dt;
        let coupling = self.cfg.debris_wind_coupling;
        self.rigid.world.cfg.gravity = Vec3::from_array(world.gravity);
        self.rigid.sync_world(world.bodies());

        // Queued bond breaks and falls (budgeted).
        let awake = self.rigid.awake_count();
        let spawn_budget = if awake >= self.cfg.max_active_bodies {
            0
        } else {
            self.cfg
                .max_spawns_per_step
                .min((self.cfg.max_active_bodies - awake) as u32)
        };
        for i in 0..self.destructibles.slot_count() {
            if let Some(d) = self.destructibles.at_mut(i) {
                d.process(
                    StepBudget {
                        breaks: self.cfg.max_breaks_per_step,
                        spawns: spawn_budget,
                    },
                    &mut self.rigid,
                    &mut self.sinks,
                );
            }
        }

        // Rigid bodies: field accelerations, then one solver step with destructible and
        // fallback-collider contacts supplied by the scene.
        {
            let fields = &self.fields;
            self.rigid.add_velocity(dt, &|p, v| {
                let s = sample_fields(fields.iter().map(|(_, f)| f), MASK_DEBRIS, p, time, dt);
                s.accel + s.delta_v / dt + (s.wind - v) * (if s.wind != Vec3::ZERO { coupling } else { 0.0 })
            });
        }
        {
            let DebrisBodies { world: rw, fallback, .. } = &mut self.rigid;
            let mut src = SceneSource { dests: &mut self.destructibles, world: world.bodies(), fallback };
            rw.step_with(dt, &mut src);
        }
        self.rigid.update_meta(dt);
        self.collect_impacts();
        self.rigid.collect_world_reactions(world.bodies(), self.cfg.rigid.substeps.max(1));
        self.after_fields(world, time, dt);

        // Impacts on attached pieces become bond damage.
        let mut impacts = std::mem::take(&mut self.impact_scratch);
        impacts.clear();
        impacts.extend_from_slice(&self.rigid.impacts);
        for im in &impacts {
            if let Some(d) = self.destructibles.get_mut(im.dest) {
                d.apply_leaf_impact(im.leaf as usize, im.point, im.impulse);
            }
        }
        self.impact_scratch = impacts;

        // Hard-hit chunks split into their child clusters.
        self.split_scratch.clear();
        for (bh, b) in self.rigid.iter() {
            if b.meta.leaf_count > 1
                && !b.sleeping
                && b.impact_speed > b.meta.break_speed
                && self.split_scratch.len() < self.split_scratch.capacity()
            {
                self.split_scratch.push(bh);
            }
        }
        for k in 0..self.split_scratch.len() {
            let bh = self.split_scratch[k];
            let Some(dh) = self.rigid.get(bh).map(|b| b.meta.dest) else { continue };
            if let Some(d) = self.destructibles.get_mut(dh) {
                d.split_body(bh, &mut self.rigid, &mut self.sinks);
            }
        }

        // World bodies hitting attached pieces; reaction pushes on world bodies.
        self.world_push.clear();
        for wi in 0..world.bodies().len() {
            let wb = &world.bodies()[wi];
            if !wb.solid || !wb.dynamic || wb.inv_mass <= 0.0 || wb.label == "chaos_proxy" {
                continue;
            }
            let center = Vec3::from_array(wb.position);
            let vel = Vec3::from_array(wb.velocity);
            let radius = match &wb.kind {
                crate::physics_parry::ParryColliderKind::Sphere { radius } => *radius,
                crate::physics_parry::ParryColliderKind::Box { half_extents } => {
                    (half_extents[0] + half_extents[1] + half_extents[2]) / 3.0
                }
                _ => 0.3,
            };
            let mass = wb.mass;
            let mut total = 0.0;
            for i in 0..self.destructibles.slot_count() {
                if let Some(d) = self.destructibles.at_mut(i) {
                    total += d.collide_sphere(center, vel, radius, mass, dt);
                }
            }
            let dv = self.rigid.world_dv.get(wi).copied().unwrap_or(Vec3::ZERO);
            if dv != Vec3::ZERO || total > 0.0 {
                let mut nv = vel + dv;
                let cap = self.cfg.rigid.max_world_dv;
                if dv.length() > cap {
                    nv = vel + dv * (cap / dv.length());
                }
                if self.world_push.len() < self.world_push.capacity() {
                    self.world_push.push((wb.id, nv.to_array()));
                }
            }
        }
        for k in 0..self.world_push.len() {
            let (id, v) = self.world_push[k];
            world.set_velocity(id, v);
        }

        // Fade-out and removal of settled bodies.
        let mut removed = 0u32;
        self.split_scratch.clear();
        for (bh, b) in self.rigid.iter() {
            if b.meta.fade <= 0.0 && self.split_scratch.len() < self.split_scratch.capacity() {
                self.split_scratch.push(bh);
            }
        }
        // Capacity pressure: evict the longest-sleeping bodies first.
        let cap = self.rigid.capacity();
        if self.rigid.len() + 64 > cap {
            let mut need = self.rigid.len() + 64 - cap;
            for (bh, b) in self.rigid.iter() {
                if need == 0 || self.split_scratch.len() >= self.split_scratch.capacity() {
                    break;
                }
                if b.sleeping && b.meta.fade > 0.0 {
                    self.split_scratch.push(bh);
                    need -= 1;
                }
            }
        }
        for k in 0..self.split_scratch.len() {
            let bh = self.split_scratch[k];
            if let Some(b) = self.rigid.remove(bh) {
                if let Some(d) = self.destructibles.get_mut(b.dest) {
                    d.on_body_removed(b.head_leaf);
                }
                removed += 1;
            }
        }
        if removed > 0 {
            self.sinks.push_event(ChaosEvent::BodyRemoved { count: removed });
        }

        // Characters and world bodies see the standing part of each structure.
        for i in 0..self.destructibles.slot_count() {
            if let Some(d) = self.destructibles.at_mut(i) {
                d.sync_world_proxy(world, self.cfg.world_proxy_period);
            }
        }

        // Cloth.
        let gravity = Vec3::from_array(world.gravity);
        for i in 0..self.cloths.slot_count() {
            if let Some(c) = self.cloths.at_mut(i) {
                let fields = &self.fields;
                c.step(dt, gravity, world.bodies(), &|p| {
                    sample_fields(fields.iter().map(|(_, f)| f), MASK_CLOTH, p, time, dt)
                });
            }
        }

        for i in 0..self.softs.slot_count() {
            if let Some(s) = self.softs.at_mut(i) {
                let fields = &self.fields;
                s.step(dt, gravity, world.bodies(), &|p| {
                    sample_fields(fields.iter().map(|(_, f)| f), MASK_SOFT, p, time, dt)
                });
            }
        }

        for i in 0..self.ragdolls.slot_count() {
            if let Some(r) = self.ragdolls.at_mut(i) {
                let fields = &self.fields;
                r.step(dt, gravity, world.bodies(), &|p| {
                    sample_fields(fields.iter().map(|(_, f)| f), MASK_RAGDOLL, p, time, dt)
                });
            }
        }

        // Age fields; expired ones remove themselves.
        let mut expired: Vec<Handle> = Vec::new();
        for (fh, f) in self.fields.iter_mut() {
            f.age += dt;
            if let Some(l) = f.lifetime {
                if f.age >= l {
                    expired.push(fh);
                }
            }
        }
        for fh in expired {
            self.fields.free(fh);
        }

        // Hand tiny fragments to the callback.
        if !self.sinks.particles.is_empty() {
            self.particles_this_step += self.sinks.particles.len() as u32;
            if let Some(cb) = self.particle_cb.as_mut() {
                for p in &self.sinks.particles {
                    cb(p);
                }
            }
            self.sinks.particles.clear();
        }
        self.step_index += 1;
    }

    /// Fields that act on world bodies, kill volumes for debris, and strain on structures.
    fn after_fields(&mut self, world: &mut ParryPhysicsWorld, time: f32, dt: f32) {
        if self.fields.is_empty() {
            return;
        }
        // Kill volumes remove debris bodies (fade straight to zero).
        let mut killed: Vec<Handle> = Vec::new();
        for (bh, b) in self.rigid.iter() {
            if b.meta.fade > 0.0
                && sample_fields(self.fields.iter().map(|(_, f)| f), MASK_DEBRIS, b.pos, time, dt).kill
            {
                killed.push(bh);
            }
        }
        for bh in killed {
            if let Some(m) = self.rigid.meta_mut(bh) {
                m.fade = 0.0;
            }
        }
        // Strain fields damage destructibles.
        for (_, f) in self.fields.iter() {
            if !f.enabled || f.mask & MASK_DESTRUCT == 0 {
                continue;
            }
            if let FieldKind::Strain { rate } = f.kind {
                let radius = match f.shape {
                    FieldShape::Sphere { radius } => radius,
                    FieldShape::Capsule { radius, half_height } => radius + half_height,
                    FieldShape::Box { half } => Vec3::from_array(half).length(),
                    FieldShape::Global => 1.0e6,
                };
                let spec = DamageSpec {
                    shape: super::destruct::DamageShape::Radial { center: f.position, radius },
                    amount: rate * dt,
                    falloff: match f.falloff {
                        FieldFalloff::None => super::destruct::Falloff::None,
                        FieldFalloff::Linear | FieldFalloff::Smooth => super::destruct::Falloff::Linear,
                        FieldFalloff::Quadratic => super::destruct::Falloff::Quadratic,
                    },
                };
                for i in 0..self.destructibles.slot_count() {
                    if let Some(d) = self.destructibles.at_mut(i) {
                        d.apply_damage(&spec);
                    }
                }
            }
        }
        // World bodies: accelerations, impulses, wind drag and kill.
        let mut kills: Vec<u32> = Vec::new();
        for wi in 0..world.bodies().len() {
            let wb = &world.bodies()[wi];
            if !wb.solid || !wb.dynamic || wb.inv_mass <= 0.0 || wb.label == "chaos_proxy" {
                continue;
            }
            let p = Vec3::from_array(wb.position);
            let v = Vec3::from_array(wb.velocity);
            let s = sample_fields(self.fields.iter().map(|(_, f)| f), MASK_WORLD, p, time, dt);
            if s.kill {
                kills.push(wb.id);
                continue;
            }
            let wind_term = if s.wind != Vec3::ZERO { (s.wind - v) * self.cfg.debris_wind_coupling * dt } else { Vec3::ZERO };
            let dv = s.accel * dt + s.delta_v + wind_term;
            if dv != Vec3::ZERO && self.world_push.len() < self.world_push.capacity() {
                self.world_push.push((wb.id, (v + dv).to_array()));
            }
        }
        for k in 0..self.world_push.len() {
            let (id, v) = self.world_push[k];
            world.set_velocity(id, v);
        }
        self.world_push.clear();
        for id in kills {
            world.remove_body(id);
        }
    }

    /// Contacts against attached destructible pieces become impacts (bond damage).
    fn collect_impacts(&mut self) {
        self.rigid.impacts.clear();
        let n = self.rigid.world.transient_contacts().len();
        for k in 0..n {
            let c = self.rigid.world.transient_contacts()[k];
            let Some(key) = c.transient_key() else { continue };
            if key & (PLANE_BIT | FALLBACK_BIT) != 0 {
                continue;
            }
            let slot = (key >> 20) as usize;
            let leaf = key & 0xF_FFFF;
            let Some(dest) = self.destructibles.handle_at(slot) else { continue };
            for p in c.manifold.points() {
                if p.approach_speed > 0.4 {
                    self.rigid.push_impact(Impact {
                        dest,
                        leaf,
                        point: p.point,
                        impulse: p.normal_mass * p.approach_speed * 1.2,
                    });
                }
            }
        }
    }

    fn finish_stats(&mut self) {
        let mut s = ChaosStats {
            steps: self.step_index,
            destructibles: self.destructibles.len() as u32,
            bodies: self.rigid.len() as u32,
            contacts: self.rigid.world.stats().contact_points,
            pairs: self.rigid.world.stats().pairs,
            pairs_dropped: 0,
            impacts_dropped: self.rigid.impacts_dropped,
            events_dropped: self.sinks.events_dropped,
            particles_dropped: self.sinks.particles_dropped,
            particles_emitted_last_step: self.particles_this_step,
            ..Default::default()
        };
        s.bodies_awake = self.rigid.awake_count() as u32;
        s.bodies_sleeping = s.bodies - s.bodies_awake;
        for (_, d) in self.destructibles.iter() {
            s.leaves_attached += d.stats.attached + d.stats.unsupported;
            s.leaves_in_bodies += d.stats.in_bodies;
            s.leaves_removed += d.stats.removed;
            s.breaks_last_step += d.stats.breaks_last_step;
            s.bodies_spawned_last_step += d.stats.bodies_spawned_last_step;
            s.pending_breaks += d.stats.pending_breaks;
            s.pending_falls += d.stats.pending_falls;
        }
        s.last_step_ms = self.stats.last_step_ms;
        self.stats = s;
    }
}


/// Contact key bit for host-world colliders collided by point projection.
const FALLBACK_BIT: u32 = 1 << 29;

/// Supplies debris contacts against attached destructible pieces and against host-world
/// colliders the solver has no native shape for.
struct SceneSource<'a> {
    dests: &'a mut Pool<Destructible>,
    world: &'a [ParryBody],
    fallback: &'a [FallbackCollider],
}

impl ContactSource for SceneSource<'_> {
    fn collide(&mut self, i: usize, bodies: &Bodies, spec: f32, out: &mut Vec<ExtPoint>) {
        let Shape::Box { half } = bodies.shape[i] else { return };
        let c = bodies.shape_center(i);
        let q = bodies.rot[i];
        let r = half.length() + spec;
        for di in 0..self.dests.slot_count().min(512) {
            let Some(d) = self.dests.at_mut(di) else { continue };
            if !d.overlaps_sphere(c, r + 0.05) {
                continue;
            }
            d.contact_points((di as u32) << 20, c, q, half, spec, out);
        }
        for f in self.fallback {
            if c.x + r < f.min.x || c.x - r > f.max.x || c.y + r < f.min.y || c.y - r > f.max.y || c.z + r < f.min.z || c.z - r > f.max.z {
                continue;
            }
            let wb = &self.world[f.index as usize];
            let pose = parry3d::math::Pose::translation(wb.position[0], wb.position[1], wb.position[2]);
            for corner in 0..8u32 {
                let s = Vec3::new(
                    if corner & 1 == 0 { -1.0 } else { 1.0 },
                    if corner & 2 == 0 { -1.0 } else { 1.0 },
                    if corner & 4 == 0 { -1.0 } else { 1.0 },
                );
                let p = c + q * (half * s);
                let proj = wb.shape.project_point(&pose, parry3d::math::Vector::new(p.x, p.y, p.z), false);
                let sp = Vec3::new(proj.point.x, proj.point.y, proj.point.z);
                let diff = sp - p;
                let dist = diff.length();
                if dist < 1.0e-7 {
                    continue;
                }
                let (normal, sep) = if proj.is_inside { (-diff / dist, -dist) } else { (diff / dist, dist) };
                if sep > spec {
                    continue;
                }
                out.push(ExtPoint {
                    key: FALLBACK_BIT | f.index,
                    feature: corner,
                    point: (p + sp) * 0.5,
                    normal,
                    separation: sep,
                    friction: f.friction,
                    restitution: f.restitution,
                });
            }
        }
    }
}
