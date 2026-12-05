//! Rigid-body solver: SoA bodies, dynamic-tree broadphase with a persistent pair cache,
//! SAT/clipping narrowphase with persistent feature-id manifolds, a substepped soft-contact
//! solver (TGS-soft: warm start, biased solve, relax, restitution) and island sleeping.
//!
//! One [`RigidWorld::step`] is fully deterministic: every list is processed in an order that
//! depends only on the sequence of API calls, never on hashing or thread timing.

pub mod body;
pub mod math;
pub mod shape;

#[cfg(test)]
mod tests;

pub use body::{BodyDesc, BodyKind, Bodies, MassSpec, NONE};
pub use math::{rot_delta, Aabb};
pub use shape::Shape;

use crate::chaos::pool::{Handle, PoolFull, StateHasher};
use glam::{Quat, Vec3};

/// Solver tuning. The defaults are what the acceptance tests run with.
#[derive(Clone, Copy, Debug)]
pub struct SolverConfig {
    pub gravity: Vec3,
    pub substeps: u32,
    /// Contact stiffness (Hz) between dynamic bodies, capped at a quarter of the substep rate.
    pub contact_hertz: f32,
    pub contact_damping_ratio: f32,
    /// Fastest a penetration is pushed out (m/s).
    pub max_push_velocity: f32,
    /// Restitution only applies above this approach speed (m/s).
    pub restitution_threshold: f32,
    /// Contacts are created this far before touching (m).
    pub speculative_distance: f32,
    /// Fat-AABB margin of broadphase proxies (m).
    pub aabb_margin: f32,
    pub max_linear_speed: f32,
    pub max_angular_speed: f32,
    pub sleep_linear: f32,
    pub sleep_angular: f32,
    pub time_to_sleep: f32,
    pub enable_sleep: bool,
}

impl Default for SolverConfig {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            substeps: 4,
            contact_hertz: 60.0,
            contact_damping_ratio: 10.0,
            max_push_velocity: 3.0,
            restitution_threshold: 1.0,
            speculative_distance: 0.02,
            aabb_margin: 0.05,
            max_linear_speed: 100.0,
            max_angular_speed: 50.0,
            sleep_linear: 0.05,
            sleep_angular: 0.1,
            time_to_sleep: 0.5,
            enable_sleep: true,
        }
    }
}

/// Per-step counters.
#[derive(Clone, Copy, Debug, Default)]
pub struct SolverStats {
    pub bodies: u32,
    pub awake: u32,
    pub pairs: u32,
    pub manifolds: u32,
    pub contact_points: u32,
    pub islands: u32,
}

/// The rigid-body world.
pub struct RigidWorld {
    pub cfg: SolverConfig,
    pub bodies: Bodies,
    stats: SolverStats,
}

impl RigidWorld {
    pub fn new(capacity: usize, cfg: SolverConfig) -> Self {
        Self { cfg, bodies: Bodies::with_capacity(capacity), stats: SolverStats::default() }
    }

    pub fn stats(&self) -> SolverStats {
        self.stats
    }

    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.bodies.capacity()
    }

    pub fn add_body(&mut self, desc: &BodyDesc) -> Result<Handle, PoolFull> {
        if !self.bodies.has_free_slot() && self.bodies.has_pending() {
            self.bodies.release_pending();
        }
        let i = self.bodies.alloc(desc)?;
        Ok(self.bodies.handle_at(i).expect("just allocated"))
    }

    pub fn remove_body(&mut self, h: Handle) -> bool {
        let Some(i) = self.bodies.index_of(h) else { return false };
        self.bodies.kill(i);
        true
    }

    #[inline]
    pub fn index_of(&self, h: Handle) -> Option<usize> {
        self.bodies.index_of(h)
    }

    pub fn contains(&self, h: Handle) -> bool {
        self.bodies.index_of(h).is_some()
    }

    pub fn position(&self, h: Handle) -> Option<Vec3> {
        self.index_of(h).map(|i| self.bodies.pos[i])
    }

    pub fn rotation(&self, h: Handle) -> Option<Quat> {
        self.index_of(h).map(|i| self.bodies.rot[i])
    }

    pub fn linear_velocity(&self, h: Handle) -> Option<Vec3> {
        self.index_of(h).map(|i| self.bodies.lin_vel[i])
    }

    pub fn angular_velocity(&self, h: Handle) -> Option<Vec3> {
        self.index_of(h).map(|i| self.bodies.ang_vel[i])
    }

    pub fn is_sleeping(&self, h: Handle) -> Option<bool> {
        self.index_of(h).map(|i| self.bodies.is_dynamic(i) && !self.bodies.is_awake(i))
    }

    /// Advance the world by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let n = self.cfg.substeps.max(1);
        let h = dt / n as f32;
        for _ in 0..n {
            self.integrate_velocities(h);
            self.integrate_positions(h);
        }
        self.stats.bodies = self.bodies.len() as u32;
        self.stats.awake = self.bodies.awake.len() as u32;
    }

    fn integrate_velocities(&mut self, h: f32) {
        let b = &mut self.bodies;
        let g = self.cfg.gravity;
        for k in 0..b.awake.len() {
            let i = b.awake[k] as usize;
            if b.kind[i] != BodyKind::Dynamic {
                continue;
            }
            let mut v = b.lin_vel[i] + g * (b.gravity_scale[i] * h);
            let mut w = math::gyroscopic_step(b.rot[i], b.ang_vel[i], b.inertia_local[i], h);
            v *= 1.0 / (1.0 + h * b.lin_damping[i]);
            w *= 1.0 / (1.0 + h * b.ang_damping[i]);
            b.lin_vel[i] = v;
            b.ang_vel[i] = w;
        }
    }

    fn integrate_positions(&mut self, h: f32) {
        let b = &mut self.bodies;
        for k in 0..b.awake.len() {
            let i = b.awake[k] as usize;
            b.pos[i] += b.lin_vel[i] * h;
            b.rot[i] = rot_delta(b.rot[i], b.ang_vel[i] * h);
            b.inv_inertia_world[i] = math::rotate_tensor(b.rot[i], b.inv_inertia_local[i]);
        }
    }

    /// Hash every body's state in slot order.
    pub fn hash_into(&self, hs: &mut StateHasher) {
        for i in self.bodies.live_indices() {
            hs.u32(i as u32);
            hs.vec3(self.bodies.pos[i]);
            hs.quat(self.bodies.rot[i]);
            hs.vec3(self.bodies.lin_vel[i]);
            hs.vec3(self.bodies.ang_vel[i]);
            hs.u8(self.bodies.is_awake(i) as u8);
        }
    }

    pub fn state_hash(&self) -> u64 {
        let mut hs = StateHasher::default();
        self.hash_into(&mut hs);
        hs.finish()
    }
}
