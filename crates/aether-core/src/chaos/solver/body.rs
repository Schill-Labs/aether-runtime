//! Structure-of-arrays rigid-body storage with generational handles.
//!
//! Every attribute lives in its own array indexed by slot. Slots are allocated from a free
//! list (lowest index first, like [`Pool`](crate::chaos::pool::Pool)) and handed out as
//! [`Handle`]s whose generation is bumped when the slot is freed, so a stale handle never
//! aliases a recycled body. Storage is reserved up front; nothing reallocates per step.

use super::math::Aabb;
use super::shape::{mass_properties, Shape};
use crate::chaos::pool::{Handle, PoolFull};
use glam::{Mat3, Quat, Vec3};

pub const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    /// Simulated; responds to forces and contacts.
    Dynamic,
    /// Never moves (infinite mass).
    Static,
    /// Moved by its velocity only (infinite mass, pushes dynamic bodies).
    Kinematic,
}

/// How a body's mass is defined.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MassSpec {
    /// From the shape volume (kg / m^3).
    Density(f32),
    /// Explicit mass and body-frame inertia about the COM.
    Explicit { mass: f32, inertia: Mat3 },
}

/// Everything needed to create a body.
#[derive(Clone, Copy, Debug)]
pub struct BodyDesc {
    pub kind: BodyKind,
    pub position: Vec3,
    pub rotation: Quat,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
    pub shape: Shape,
    /// Shape centre relative to the centre of mass, body frame.
    pub shape_offset: Vec3,
    pub mass: MassSpec,
    pub friction: f32,
    pub restitution: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub gravity_scale: f32,
    /// Free-form tag for the owner (not used by the solver).
    pub user: u64,
}

impl Default for BodyDesc {
    fn default() -> Self {
        Self {
            kind: BodyKind::Dynamic,
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            shape: Shape::Box { half: Vec3::splat(0.5) },
            shape_offset: Vec3::ZERO,
            mass: MassSpec::Density(1000.0),
            friction: 0.6,
            restitution: 0.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            gravity_scale: 1.0,
            user: 0,
        }
    }
}

impl BodyDesc {
    pub fn dynamic_box(position: Vec3, half: Vec3) -> Self {
        Self { position, shape: Shape::Box { half }, ..Default::default() }
    }

    pub fn dynamic_sphere(position: Vec3, radius: f32) -> Self {
        Self { position, shape: Shape::Sphere { radius }, ..Default::default() }
    }

    pub fn static_box(position: Vec3, rotation: Quat, half: Vec3) -> Self {
        Self { kind: BodyKind::Static, position, rotation, shape: Shape::Box { half }, ..Default::default() }
    }

    pub fn ground_plane(normal: Vec3, offset: f32) -> Self {
        Self {
            kind: BodyKind::Static,
            shape: Shape::Plane { normal: normal.normalize(), offset },
            ..Default::default()
        }
    }
}

/// SoA body storage. Public arrays are indexed by `Handle::index`.
pub struct Bodies {
    pub(crate) generation: Vec<u32>,
    pub(crate) alive: Vec<bool>,
    free: Vec<u32>,
    /// Freed slots whose contacts have not been purged yet (reused after the purge).
    pub(crate) pending_free: Vec<u32>,
    live: usize,

    pub kind: Vec<BodyKind>,
    pub pos: Vec<Vec3>,
    pub rot: Vec<Quat>,
    pub lin_vel: Vec<Vec3>,
    pub ang_vel: Vec<Vec3>,
    pub inv_mass: Vec<f32>,
    pub mass: Vec<f32>,
    pub inertia_local: Vec<Mat3>,
    pub inv_inertia_local: Vec<Mat3>,
    pub inv_inertia_world: Vec<Mat3>,
    pub shape: Vec<Shape>,
    pub shape_offset: Vec<Vec3>,
    pub friction: Vec<f32>,
    pub restitution: Vec<f32>,
    pub lin_damping: Vec<f32>,
    pub ang_damping: Vec<f32>,
    pub gravity_scale: Vec<f32>,
    pub user: Vec<u64>,
    /// Largest approach speed of any contact on the body during the last step (m/s).
    pub impact_speed: Vec<f32>,
    pub sleep_time: Vec<f32>,
    /// Pose the body has stayed near since its sleep timer started (sleep anchor).
    pub sleep_pos: Vec<Vec3>,
    pub sleep_rot: Vec<Quat>,
    /// Sleeping island id, or `NONE` when awake / static.
    pub sleep_island: Vec<u32>,
    /// Position in the awake list, or `NONE`.
    pub awake_slot: Vec<u32>,
    /// Broadphase proxy id, or `NONE` (planes).
    pub proxy: Vec<u32>,
    /// Fat AABB stored in the broadphase.
    pub fat: Vec<Aabb>,
    /// Number of touching contacts last step (manifolds with at least one point).
    pub touching: Vec<u16>,

    /// Awake dynamic and kinematic bodies, in a deterministic order.
    pub(crate) awake: Vec<u32>,
}

impl Bodies {
    pub fn with_capacity(capacity: usize) -> Self {
        let capacity = capacity.clamp(1, (u32::MAX - 1) as usize);
        Self {
            generation: vec![1; capacity],
            alive: vec![false; capacity],
            free: (0..capacity as u32).rev().collect(),
            pending_free: Vec::with_capacity(capacity),
            live: 0,
            kind: vec![BodyKind::Static; capacity],
            pos: vec![Vec3::ZERO; capacity],
            rot: vec![Quat::IDENTITY; capacity],
            lin_vel: vec![Vec3::ZERO; capacity],
            ang_vel: vec![Vec3::ZERO; capacity],
            inv_mass: vec![0.0; capacity],
            mass: vec![0.0; capacity],
            inertia_local: vec![Mat3::ZERO; capacity],
            inv_inertia_local: vec![Mat3::ZERO; capacity],
            inv_inertia_world: vec![Mat3::ZERO; capacity],
            shape: vec![Shape::Sphere { radius: 1.0 }; capacity],
            shape_offset: vec![Vec3::ZERO; capacity],
            friction: vec![0.0; capacity],
            restitution: vec![0.0; capacity],
            lin_damping: vec![0.0; capacity],
            ang_damping: vec![0.0; capacity],
            gravity_scale: vec![1.0; capacity],
            user: vec![0; capacity],
            impact_speed: vec![0.0; capacity],
            sleep_time: vec![0.0; capacity],
            sleep_pos: vec![Vec3::ZERO; capacity],
            sleep_rot: vec![Quat::IDENTITY; capacity],
            sleep_island: vec![NONE; capacity],
            awake_slot: vec![NONE; capacity],
            proxy: vec![NONE; capacity],
            fat: vec![Aabb::EMPTY; capacity],
            touching: vec![0; capacity],
            awake: Vec::with_capacity(capacity),
        }
    }

    pub fn capacity(&self) -> usize {
        self.alive.len()
    }

    pub fn len(&self) -> usize {
        self.live
    }

    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    pub fn has_free_slot(&self) -> bool {
        !self.free.is_empty()
    }

    pub fn has_pending(&self) -> bool {
        !self.pending_free.is_empty()
    }

    /// Resolve a handle to a slot index if it is live and current.
    #[inline]
    pub fn index_of(&self, h: Handle) -> Option<usize> {
        let i = h.index as usize;
        (i < self.alive.len() && self.alive[i] && self.generation[i] == h.generation).then_some(i)
    }

    #[inline]
    pub fn handle_at(&self, i: usize) -> Option<Handle> {
        (i < self.alive.len() && self.alive[i]).then(|| Handle { index: i as u32, generation: self.generation[i] })
    }

    #[inline]
    pub fn is_alive(&self, i: usize) -> bool {
        self.alive[i]
    }

    #[inline]
    pub fn is_dynamic(&self, i: usize) -> bool {
        self.kind[i] == BodyKind::Dynamic
    }

    #[inline]
    pub fn is_awake(&self, i: usize) -> bool {
        self.awake_slot[i] != NONE
    }

    /// Iterate live slot indices in slot order (deterministic).
    pub fn live_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.alive.iter().enumerate().filter(|(_, a)| **a).map(|(i, _)| i)
    }

    pub fn awake_list(&self) -> &[u32] {
        &self.awake
    }

    /// Allocate a slot and fill it from `desc`. The caller registers the broadphase proxy.
    pub fn alloc(&mut self, d: &BodyDesc) -> Result<usize, PoolFull> {
        let Some(i) = self.free.pop() else {
            return Err(PoolFull { capacity: self.capacity() });
        };
        let i = i as usize;
        self.alive[i] = true;
        self.live += 1;
        self.kind[i] = if d.shape.is_plane() { BodyKind::Static } else { d.kind };
        self.pos[i] = d.position;
        self.rot[i] = d.rotation.normalize();
        let moving = self.kind[i] != BodyKind::Static;
        self.lin_vel[i] = if moving { d.linear_velocity } else { Vec3::ZERO };
        self.ang_vel[i] = if moving { d.angular_velocity } else { Vec3::ZERO };
        self.shape[i] = d.shape;
        self.shape_offset[i] = d.shape_offset;
        if self.kind[i] == BodyKind::Dynamic {
            let (mass, inertia) = match d.mass {
                MassSpec::Density(rho) => mass_properties(&d.shape, d.shape_offset, rho),
                MassSpec::Explicit { mass, inertia } => (mass.max(1.0e-6), inertia),
            };
            self.mass[i] = mass;
            self.inv_mass[i] = 1.0 / mass;
            self.inertia_local[i] = inertia;
            let det = inertia.determinant();
            self.inv_inertia_local[i] =
                if det.is_finite() && det.abs() > 1.0e-30 { inertia.inverse() } else { Mat3::ZERO };
        } else {
            self.mass[i] = 0.0;
            self.inv_mass[i] = 0.0;
            self.inertia_local[i] = Mat3::ZERO;
            self.inv_inertia_local[i] = Mat3::ZERO;
        }
        self.inv_inertia_world[i] = super::math::rotate_tensor(self.rot[i], self.inv_inertia_local[i]);
        self.friction[i] = d.friction.max(0.0);
        self.restitution[i] = d.restitution.clamp(0.0, 1.0);
        self.lin_damping[i] = d.linear_damping.max(0.0);
        self.ang_damping[i] = d.angular_damping.max(0.0);
        self.gravity_scale[i] = d.gravity_scale;
        self.user[i] = d.user;
        self.impact_speed[i] = 0.0;
        self.sleep_time[i] = 0.0;
        self.sleep_pos[i] = self.pos[i];
        self.sleep_rot[i] = self.rot[i];
        self.sleep_island[i] = NONE;
        self.awake_slot[i] = NONE;
        self.proxy[i] = NONE;
        self.fat[i] = Aabb::EMPTY;
        self.touching[i] = 0;
        if moving {
            self.push_awake(i);
        }
        Ok(i)
    }

    /// Mark a slot dead. Its index is reused only after [`Self::release_pending`].
    pub fn kill(&mut self, i: usize) {
        if !self.alive[i] {
            return;
        }
        self.remove_awake(i);
        self.alive[i] = false;
        self.live -= 1;
        self.generation[i] = self.generation[i].wrapping_add(1).max(1);
        self.sleep_island[i] = NONE;
        self.proxy[i] = NONE;
        self.pending_free.push(i as u32);
    }

    /// Return purged slots to the free list (lowest index allocated first).
    pub fn release_pending(&mut self) {
        if self.pending_free.is_empty() {
            return;
        }
        self.pending_free.sort_unstable_by(|a, b| b.cmp(a));
        // Keep the free list popping the lowest index first.
        let mut merged: Vec<u32> = Vec::with_capacity(self.free.len() + self.pending_free.len());
        merged.extend_from_slice(&self.free);
        merged.extend_from_slice(&self.pending_free);
        merged.sort_unstable_by(|a, b| b.cmp(a));
        self.free.clear();
        self.free.extend_from_slice(&merged);
        self.pending_free.clear();
    }

    pub(crate) fn push_awake(&mut self, i: usize) {
        if self.awake_slot[i] == NONE {
            self.awake_slot[i] = self.awake.len() as u32;
            self.awake.push(i as u32);
        }
    }

    pub(crate) fn remove_awake(&mut self, i: usize) {
        let s = self.awake_slot[i];
        if s == NONE {
            return;
        }
        let s = s as usize;
        self.awake.swap_remove(s);
        if s < self.awake.len() {
            let moved = self.awake[s] as usize;
            self.awake_slot[moved] = s as u32;
        }
        self.awake_slot[i] = NONE;
    }

    /// World centre of the collision shape.
    #[inline]
    pub fn shape_center(&self, i: usize) -> Vec3 {
        self.pos[i] + self.rot[i] * self.shape_offset[i]
    }

    /// Tight world AABB of the shape.
    #[inline]
    pub fn aabb(&self, i: usize) -> Aabb {
        self.shape[i].aabb(self.shape_center(i), self.rot[i])
    }

    /// Kinetic energy (translational + rotational).
    pub fn kinetic_energy(&self, i: usize) -> f32 {
        if self.inv_mass[i] == 0.0 {
            return 0.0;
        }
        let wb = self.rot[i].conjugate() * self.ang_vel[i];
        0.5 * self.mass[i] * self.lin_vel[i].length_squared() + 0.5 * wb.dot(self.inertia_local[i] * wb)
    }

    /// Velocity of a world point attached to body `i`.
    #[inline]
    pub fn point_velocity(&self, i: usize, p: Vec3) -> Vec3 {
        self.lin_vel[i] + self.ang_vel[i].cross(p - self.pos[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_are_generational_and_slots_reused_after_release() {
        let mut b = Bodies::with_capacity(2);
        let d = BodyDesc::dynamic_box(Vec3::ZERO, Vec3::splat(0.5));
        let a = b.alloc(&d).unwrap();
        let h = b.handle_at(a).unwrap();
        let c = b.alloc(&d).unwrap();
        assert_eq!((a, c), (0, 1));
        assert!(b.alloc(&d).is_err());
        b.kill(a);
        assert!(b.index_of(h).is_none());
        assert!(b.alloc(&d).is_err(), "slot only reused after the purge");
        b.release_pending();
        let again = b.alloc(&d).unwrap();
        assert_eq!(again, 0);
        assert_ne!(b.handle_at(again).unwrap(), h);
        assert_eq!(b.awake_list().len(), 2);
    }
}
