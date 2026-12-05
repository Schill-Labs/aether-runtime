//! Rigid-body solver: SoA bodies, dynamic-tree broadphase with a persistent pair cache,
//! SAT/clipping narrowphase with persistent feature-id manifolds, a substepped soft-contact
//! solver (TGS-soft: warm start, biased solve, relax, restitution) and island sleeping.
//!
//! One [`RigidWorld::step`] is fully deterministic: every list is processed in an order that
//! depends only on the sequence of API calls, never on hashing or thread timing.

pub mod body;
pub mod broadphase;
pub mod contact;
pub mod island;
pub mod math;
pub mod narrow;
pub mod shape;

#[cfg(test)]
mod tests;

pub use body::{Bodies, BodyDesc, BodyKind, MassSpec, NONE};
pub use contact::{Contact, ContactPoint, Manifold, PLANE_BIT, TRANSIENT_BIT};
pub use math::{rot_delta, Aabb};
pub use shape::Shape;

use crate::chaos::pool::{Handle, PoolFull, StateHasher};
use broadphase::DynamicTree;
use contact::{pair_key, transient_contact_key, Constraint, PrepBody, Softness, SolverBody};
use glam::{Quat, Vec3};
use island::{wake_body, SleepIslands, UnionFind};
use math::FxHashMap;
use narrow::{Posed, RawManifold, RawPoint};

/// Solver tuning. The defaults are what the acceptance tests run with.
#[derive(Clone, Copy, Debug)]
pub struct SolverConfig {
    pub gravity: Vec3,
    pub substeps: u32,
    /// Biased velocity iterations per substep.
    pub iterations: u32,
    /// Unbiased (relax) iterations per substep.
    pub relax_iterations: u32,
    /// Contact stiffness (Hz) between dynamic bodies, capped at a quarter of the substep rate.
    /// Contacts against static geometry use twice this.
    pub contact_hertz: f32,
    pub contact_damping_ratio: f32,
    /// Stiffness multiplier for contacts against static / kinematic bodies.
    pub static_hertz_scale: f32,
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
    /// Run the relax pass in reverse order (symmetric Gauss-Seidel).
    pub symmetric: bool,
    /// Alternate the point order inside manifolds between substeps.
    pub alternate: bool,
    /// Friction at the manifold centre (2 tangent rows + twist) instead of per point.
    pub patch_friction: bool,
    /// Lever arm (m) of torsional friction and rolling resistance on single-point (curved)
    /// contacts. Stops balls spinning or rolling forever so piles can sleep.
    pub rolling_resistance: f32,
    /// Solve body-body contacts top-down instead of bottom-up.
    pub top_down: bool,
    /// Reverse the constraint order on odd substeps.
    pub alternate_constraints: bool,
    /// Soft contacts (impulse leak, load-dependent compression) instead of rigid rows with
    /// a soft push-out.
    pub soft_contacts: bool,
    /// Penetration tolerated before rigid rows push out (m).
    pub linear_slop: f32,
}

impl Default for SolverConfig {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            substeps: 8,
            iterations: 1,
            relax_iterations: 3,
            contact_hertz: 120.0,
            contact_damping_ratio: 10.0,
            static_hertz_scale: 1.0,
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
            symmetric: false,
            alternate: true,
            patch_friction: true,
            rolling_resistance: 0.01,
            top_down: false,
            alternate_constraints: false,
            soft_contacts: true,
            linear_slop: 0.001,
        }
    }
}

/// Islands at least this large may sleep partially (see `update_islands`).
const PARTIAL_SLEEP_MIN_ISLAND: u32 = 32;
/// ... when at most one body in this many is still restless.
const PARTIAL_SLEEP_RESTLESS_RATIO: u32 = 50;
/// A touching awake body wakes a sleeping partner when faster than this multiple of the sleep
/// speed (a new touch always wakes).
const WAKE_SPEED_FACTOR: f32 = 4.0;

/// Per-step counters.
#[derive(Clone, Copy, Debug, Default)]
pub struct SolverStats {
    pub bodies: u32,
    pub awake: u32,
    pub pairs: u32,
    pub manifolds: u32,
    pub contact_points: u32,
    pub islands_sleeping: u32,
    pub proxies_moved: u32,
    /// Wall-clock time of the last step's phases in milliseconds: broadphase and pair finding,
    /// narrowphase, transient (plane / external) contacts, solver, islands. Diagnostic only;
    /// never feeds back into the simulation.
    pub phase_ms: [f32; 5],
}

/// One contact point reported by a [`ContactSource`] for body geometry it owns.
#[derive(Clone, Copy, Debug, Default)]
pub struct ExtPoint {
    /// Caller key of the touched geometry (< 2^30). Points sharing a key and a normal form
    /// one manifold.
    pub key: u32,
    /// Feature id, stable across steps, for warm starting.
    pub feature: u32,
    pub point: Vec3,
    /// From the body towards the external geometry.
    pub normal: Vec3,
    pub separation: f32,
    pub friction: f32,
    pub restitution: f32,
}

/// Supplies contacts against geometry that is not a solver body (e.g. the attached pieces
/// of a destructible, triangle meshes). Called once per awake dynamic body per step.
pub trait ContactSource {
    fn collide(&mut self, body: usize, bodies: &Bodies, speculative: f32, out: &mut Vec<ExtPoint>);
}

/// No external geometry.
pub struct NoSource;

impl ContactSource for NoSource {
    fn collide(&mut self, _: usize, _: &Bodies, _: f32, _: &mut Vec<ExtPoint>) {}
}

/// The rigid-body world.
pub struct RigidWorld {
    pub cfg: SolverConfig,
    pub bodies: Bodies,
    tree: DynamicTree,
    /// Static plane bodies (not in the tree).
    planes: Vec<u32>,
    /// Persistent body-body contacts.
    pairs: Vec<Contact>,
    pair_map: FxHashMap<u64, u32>,
    /// Plane and external contacts, rebuilt every step.
    transient: Vec<Contact>,
    /// Warm-start cache of transient contacts: (contact key, point id, normal, tangent).
    warm: Vec<(u64, u32, f32, Vec3)>,
    islands: SleepIslands,
    // Scratch (reused; no per-step allocation once warm).
    moved: Vec<u32>,
    moved_flag: Vec<bool>,
    new_pairs: Vec<u64>,
    ext: Vec<ExtPoint>,
    /// Narrowphase results per pair (computed in parallel, consumed in pair order).
    narrow_out: Vec<(u8, RawManifold)>,
    solver_bodies: Vec<SolverBody>,
    solver_index: Vec<u32>,
    pos0: Vec<Vec3>,
    rot0: Vec<Quat>,
    constraints: Vec<Constraint>,
    order: Vec<(u64, u32)>,
    uf: UnionFind,
    island_min: Vec<f32>,
    /// Per island root: (members, restless members, has a kinematic body).
    island_census: Vec<(u32, u32, bool)>,
    island_members: Vec<u32>,
    island_order: Vec<(u32, u32)>,
    stats: SolverStats,
}

const TRANSIENT_SRC: u32 = 1 << 31;

impl RigidWorld {
    pub fn new(capacity: usize, cfg: SolverConfig) -> Self {
        let cap = capacity.max(1);
        Self {
            cfg,
            bodies: Bodies::with_capacity(cap),
            tree: DynamicTree::with_capacity(cap),
            planes: Vec::new(),
            pairs: Vec::with_capacity(cap * 2),
            pair_map: FxHashMap::with_capacity_and_hasher(cap * 2, Default::default()),
            transient: Vec::with_capacity(cap),
            warm: Vec::with_capacity(cap * 4),
            islands: SleepIslands::default(),
            moved: Vec::with_capacity(cap),
            moved_flag: vec![false; cap],
            new_pairs: Vec::with_capacity(cap * 2),
            ext: Vec::with_capacity(256),
            narrow_out: Vec::new(),
            solver_bodies: Vec::with_capacity(cap + 1),
            solver_index: vec![NONE; cap],
            pos0: Vec::with_capacity(cap),
            rot0: Vec::with_capacity(cap),
            constraints: Vec::with_capacity(cap * 2),
            order: Vec::with_capacity(cap * 2),
            uf: UnionFind::default(),
            island_min: Vec::with_capacity(cap),
            island_census: Vec::with_capacity(cap),
            island_members: Vec::with_capacity(cap),
            island_order: Vec::with_capacity(cap),
            stats: SolverStats::default(),
        }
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
            self.purge();
        }
        let ok = desc.shape.validate().is_ok() && desc.position.is_finite() && desc.rotation.is_finite();
        if !ok {
            return Err(PoolFull { capacity: 0 });
        }
        let i = self.bodies.alloc(desc)?;
        if self.bodies.shape[i].is_plane() {
            self.planes.push(i as u32);
        } else {
            let fat = self.bodies.aabb(i).expand(self.cfg.speculative_distance + self.cfg.aabb_margin);
            self.bodies.fat[i] = fat;
            self.bodies.proxy[i] = self.tree.create_proxy(fat, i as u32);
            self.mark_moved(i);
        }
        Ok(self.bodies.handle_at(i).expect("just allocated"))
    }

    pub fn remove_body(&mut self, h: Handle) -> bool {
        let Some(i) = self.bodies.index_of(h) else { return false };
        if self.bodies.proxy[i] != NONE {
            self.tree.destroy_proxy(self.bodies.proxy[i]);
        } else if let Some(k) = self.planes.iter().position(|p| *p as usize == i) {
            self.planes.remove(k);
        }
        if self.moved_flag[i] {
            self.moved_flag[i] = false;
            if let Some(k) = self.moved.iter().position(|m| *m as usize == i) {
                self.moved.swap_remove(k);
            }
        }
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

    /// Number of sleeping dynamic bodies.
    pub fn sleeping_count(&self) -> usize {
        self.bodies.live_indices().filter(|&i| self.bodies.is_dynamic(i) && !self.bodies.is_awake(i)).count()
    }

    pub fn awake_count(&self) -> usize {
        self.bodies.awake.len()
    }

    /// Wake a body (and its sleeping island).
    pub fn wake(&mut self, h: Handle) {
        if let Some(i) = self.index_of(h) {
            wake_body(i, &mut self.bodies, &mut self.islands);
        }
    }

    pub fn set_velocity(&mut self, h: Handle, lin: Vec3, ang: Vec3) {
        if let Some(i) = self.index_of(h) {
            if self.bodies.kind[i] == BodyKind::Static {
                return;
            }
            self.bodies.lin_vel[i] = lin;
            self.bodies.ang_vel[i] = ang;
            wake_body(i, &mut self.bodies, &mut self.islands);
        }
    }

    /// Apply an impulse at a world point (wakes the body).
    pub fn apply_impulse(&mut self, h: Handle, impulse: Vec3, at: Vec3) {
        if let Some(i) = self.index_of(h) {
            if self.bodies.kind[i] != BodyKind::Dynamic {
                return;
            }
            let b = &mut self.bodies;
            b.lin_vel[i] += impulse * b.inv_mass[i];
            let r = at - b.pos[i];
            b.ang_vel[i] += b.inv_inertia_world[i] * r.cross(impulse);
            wake_body(i, &mut self.bodies, &mut self.islands);
        }
    }

    /// Teleport a body (static, kinematic or dynamic). Wakes bodies around the new pose.
    pub fn set_transform(&mut self, h: Handle, pos: Vec3, rot: Quat) {
        let Some(i) = self.index_of(h) else { return };
        self.bodies.pos[i] = pos;
        self.bodies.rot[i] = rot.normalize();
        self.bodies.inv_inertia_world[i] = math::rotate_tensor(self.bodies.rot[i], self.bodies.inv_inertia_local[i]);
        if self.bodies.proxy[i] != NONE {
            let fat = self.bodies.aabb(i).expand(self.cfg.speculative_distance + self.cfg.aabb_margin);
            self.bodies.fat[i] = fat;
            self.tree.move_proxy(self.bodies.proxy[i], fat);
            self.mark_moved(i);
            let mut hits = std::mem::take(&mut self.new_pairs);
            hits.clear();
            self.tree.query(&fat, |j| hits.push(j as u64));
            for &j in &hits {
                wake_body(j as usize, &mut self.bodies, &mut self.islands);
            }
            hits.clear();
            self.new_pairs = hits;
        }
        wake_body(i, &mut self.bodies, &mut self.islands);
    }

    fn mark_moved(&mut self, i: usize) {
        if !self.moved_flag[i] {
            self.moved_flag[i] = true;
            self.moved.push(i as u32);
        }
    }

    /// Persistent body-body contacts (touching or speculative).
    pub fn contacts(&self) -> &[Contact] {
        &self.pairs
    }

    /// Plane and external contacts of the last step.
    pub fn transient_contacts(&self) -> &[Contact] {
        &self.transient
    }

    /// Drop contacts of removed bodies (waking what they touched) and recycle their slots.
    fn purge(&mut self) {
        if !self.bodies.has_pending() {
            return;
        }
        let mut k = 0;
        while k < self.pairs.len() {
            let c = self.pairs[k];
            let (a, b) = (c.a as usize, c.b as usize);
            let (la, lb) = (self.bodies.alive[a], self.bodies.alive[b]);
            if la && lb {
                k += 1;
                continue;
            }
            if c.touching() {
                if la {
                    wake_body(a, &mut self.bodies, &mut self.islands);
                }
                if lb {
                    wake_body(b, &mut self.bodies, &mut self.islands);
                }
            }
            self.remove_pair(k);
        }
        self.bodies.release_pending();
    }

    fn remove_pair(&mut self, k: usize) {
        let key = self.pairs[k].key;
        self.pair_map.remove(&key);
        self.pairs.swap_remove(k);
        if k < self.pairs.len() {
            let moved_key = self.pairs[k].key;
            self.pair_map.insert(moved_key, k as u32);
        }
    }

    /// Advance the world by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        self.step_with(dt, &mut NoSource);
    }

    /// Advance by `dt`, adding contacts from `source` for every awake dynamic body.
    pub fn step_with(&mut self, dt: f32, source: &mut dyn ContactSource) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let t0 = std::time::Instant::now();
        self.purge();
        self.update_broadphase(dt);
        self.find_new_pairs();
        let t1 = std::time::Instant::now();
        self.update_pairs();
        let t2 = std::time::Instant::now();
        self.build_transient(source);
        let t3 = std::time::Instant::now();
        self.solve(dt);
        let t4 = std::time::Instant::now();
        self.update_islands(dt);
        let t5 = std::time::Instant::now();
        let ms = |a: std::time::Instant, b: std::time::Instant| (b - a).as_secs_f32() * 1000.0;
        self.stats.phase_ms = [ms(t0, t1), ms(t1, t2), ms(t2, t3), ms(t3, t4), ms(t4, t5)];
        let b = &self.bodies;
        self.stats.bodies = b.len() as u32;
        self.stats.awake = b.awake.len() as u32;
        self.stats.pairs = self.pairs.len() as u32;
        self.stats.islands_sleeping = self.islands.live as u32;
    }

    fn update_broadphase(&mut self, dt: f32) {
        let margin = self.cfg.aabb_margin;
        let spec = self.cfg.speculative_distance;
        for k in 0..self.bodies.awake.len() {
            let i = self.bodies.awake[k] as usize;
            if self.bodies.proxy[i] == NONE {
                continue;
            }
            let tight = self.bodies.aabb(i).expand(spec);
            if self.bodies.fat[i].contains(&tight) {
                continue;
            }
            // Fatten along the velocity so fast bodies are not reinserted every step.
            let d = self.bodies.lin_vel[i] * dt;
            let mut fat = tight.expand(margin);
            fat.min += d.min(Vec3::ZERO);
            fat.max += d.max(Vec3::ZERO);
            self.bodies.fat[i] = fat;
            self.tree.move_proxy(self.bodies.proxy[i], fat);
            self.mark_moved(i);
        }
        self.stats.proxies_moved = self.moved.len() as u32;
    }

    fn find_new_pairs(&mut self) {
        if self.moved.is_empty() {
            return;
        }
        self.moved.sort_unstable();
        self.new_pairs.clear();
        let mut new_pairs = std::mem::take(&mut self.new_pairs);
        for k in 0..self.moved.len() {
            let i = self.moved[k];
            let iu = i as usize;
            if !self.bodies.alive[iu] {
                continue;
            }
            let fat = self.bodies.fat[iu];
            let dyn_i = self.bodies.kind[iu] != BodyKind::Static;
            let bodies = &self.bodies;
            let moved_flag = &self.moved_flag;
            self.tree.query(&fat, |j| {
                if j == i {
                    return;
                }
                let ju = j as usize;
                // Both moved: the lower index reports the pair.
                if moved_flag[ju] && j < i {
                    return;
                }
                let dyn_j = bodies.kind[ju] != BodyKind::Static;
                if !(dyn_i || dyn_j) {
                    return;
                }
                // Need at least one dynamic body.
                if bodies.kind[iu] != BodyKind::Dynamic && bodies.kind[ju] != BodyKind::Dynamic {
                    return;
                }
                new_pairs.push(pair_key(i, j));
            });
        }
        for &i in &self.moved {
            self.moved_flag[i as usize] = false;
        }
        self.moved.clear();
        new_pairs.sort_unstable();
        new_pairs.dedup();
        for &key in &new_pairs {
            if self.pair_map.contains_key(&key) {
                continue;
            }
            let (a, b) = ((key >> 32) as u32, key as u32);
            let (au, bu) = (a as usize, b as usize);
            let c = Contact {
                a,
                b,
                key,
                manifold: Manifold::default(),
                friction: (self.bodies.friction[au] * self.bodies.friction[bu]).sqrt(),
                restitution: self.bodies.restitution[au].max(self.bodies.restitution[bu]),
            };
            self.pair_map.insert(key, self.pairs.len() as u32);
            self.pairs.push(c);
        }
        new_pairs.clear();
        self.new_pairs = new_pairs;
    }

    #[inline]
    /// Whether awake body `i` is moving fast enough to wake a sleeping body it touches.
    fn wakes_partner(&self, i: usize) -> bool {
        let b = &self.bodies;
        if !b.is_awake(i) {
            return false;
        }
        let f = WAKE_SPEED_FACTOR;
        b.kind[i] == BodyKind::Kinematic
            || b.lin_vel[i].length() > f * self.cfg.sleep_linear
            || b.ang_vel[i].length() > f * self.cfg.sleep_angular
    }

    fn posed(&self, i: usize) -> Posed {
        Posed { shape: self.bodies.shape[i], c: self.bodies.shape_center(i), q: self.bodies.rot[i] }
    }

    /// Narrowphase on every pair with an awake side; drop pairs whose fat boxes separated.
    fn update_pairs(&mut self) {
        const SKIP: u8 = 0;
        const SEPARATED: u8 = 1;
        const COLLIDED: u8 = 2;
        let spec = self.cfg.speculative_distance;
        // Pass 1 (read-only): narrowphase for every pair with an awake side. Each result depends
        // only on its own pair. A rayon version of this loop was measured slower on the shared
        // benchmark machine (all cores already busy), so it runs on the calling thread.
        let mut out = std::mem::take(&mut self.narrow_out);
        out.clear();
        out.resize(self.pairs.len(), (SKIP, RawManifold::default()));
        {
            let this = &*self;
            let work = |(k, o): (usize, &mut (u8, RawManifold))| {
                let c = &this.pairs[k];
                let (a, b) = (c.a as usize, c.b as usize);
                if !this.bodies.is_awake(a) && !this.bodies.is_awake(b) {
                    return;
                }
                if !this.bodies.fat[a].overlaps(&this.bodies.fat[b]) {
                    o.0 = SEPARATED;
                    return;
                }
                o.1 = narrow::collide(&this.posed(a), &this.posed(b), spec);
                o.0 = COLLIDED;
            };
            out.iter_mut().enumerate().for_each(work);
        }
        // Pass 2 (sequential, pair order): apply results, wake partners, drop separated pairs.
        let mut k = 0;
        while k < self.pairs.len() {
            let c = self.pairs[k];
            let (a, b) = (c.a as usize, c.b as usize);
            match out[k].0 {
                SEPARATED => {
                    if c.touching() {
                        // Losing support wakes the other side.
                        wake_body(a, &mut self.bodies, &mut self.islands);
                        wake_body(b, &mut self.bodies, &mut self.islands);
                    }
                    self.remove_pair(k);
                    out.swap_remove(k);
                    continue;
                }
                COLLIDED => {
                    let raw = out[k].1;
                    let new_touch = !c.touching();
                    self.pairs[k].manifold.update_from(&raw);
                    if raw.count > 0 {
                        // A new touch, or a fast awake partner, wakes a sleeping body (its
                        // whole island). A slow partner that was already touching does not:
                        // the sleeper acts as static for it (partial island sleep).
                        let (wa, wb) = (self.bodies.is_awake(a), self.bodies.is_awake(b));
                        if !wa && (new_touch || self.wakes_partner(b)) {
                            wake_body(a, &mut self.bodies, &mut self.islands);
                        }
                        if !wb && (new_touch || self.wakes_partner(a)) {
                            wake_body(b, &mut self.bodies, &mut self.islands);
                        }
                    }
                }
                _ => {}
            }
            k += 1;
        }
        self.narrow_out = out;
    }

    /// Plane contacts and external contacts for awake dynamic bodies.
    fn build_transient(&mut self, source: &mut dyn ContactSource) {
        let spec = self.cfg.speculative_distance;
        // Warm-start cache from last step, sorted for binary search.
        self.warm.clear();
        for c in &self.transient {
            for p in c.manifold.points() {
                self.warm.push((c.key, p.id, p.normal_impulse, p.tangent_impulse));
            }
            if c.manifold.count > 0 {
                self.warm.push((c.key, u32::MAX, c.manifold.twist_impulse, c.manifold.friction_impulse));
                self.warm.push((c.key, u32::MAX - 1, 0.0, c.manifold.roll_impulse));
            }
        }
        self.warm.sort_unstable_by_key(|x| (x.0, x.1));
        self.transient.clear();
        let mut ext = std::mem::take(&mut self.ext);
        for k in 0..self.bodies.awake.len() {
            let i = self.bodies.awake[k] as usize;
            if self.bodies.kind[i] != BodyKind::Dynamic {
                continue;
            }
            let pa = self.posed(i);
            let reach = pa.shape.bounding_radius() + spec;
            for pk in 0..self.planes.len() {
                let p = self.planes[pk] as usize;
                let Shape::Plane { normal, offset } = self.bodies.shape[p] else { continue };
                let pp = self.posed(p);
                let (n, d) = narrow::world_plane(&pp, normal, offset);
                if n.dot(pa.c) - d > reach {
                    continue;
                }
                let mut raw = RawManifold::default();
                narrow::shape_plane(&pa, n, d, spec, &mut raw);
                if raw.count > 0 {
                    let fr = (self.bodies.friction[i] * self.bodies.friction[p]).sqrt();
                    let re = self.bodies.restitution[i].max(self.bodies.restitution[p]);
                    self.push_transient(i, PLANE_BIT | p as u32, &raw, fr, re);
                }
            }
            ext.clear();
            source.collide(i, &self.bodies, spec, &mut ext);
            if !ext.is_empty() {
                self.group_ext(i, &mut ext);
            }
        }
        self.ext = ext;
    }

    fn push_transient(&mut self, body: usize, key: u32, raw: &RawManifold, friction: f32, restitution: f32) {
        let ckey = transient_contact_key(body as u32, key);
        let mut m = Manifold { normal: raw.normal, count: raw.count as u8, ..Default::default() };
        for k in 0..raw.count {
            let r = raw.points[k];
            let mut p = ContactPoint { point: r.point, separation: r.separation, id: r.id, ..Default::default() };
            if let Ok(w) = self.warm.binary_search_by(|x| (x.0, x.1).cmp(&(ckey, r.id))) {
                p.normal_impulse = self.warm[w].2;
                p.tangent_impulse = self.warm[w].3;
            }
            m.points[k] = p;
        }
        if let Ok(w) = self.warm.binary_search_by(|x| (x.0, x.1).cmp(&(ckey, u32::MAX))) {
            m.twist_impulse = self.warm[w].2;
            m.friction_impulse = self.warm[w].3;
        }
        if let Ok(w) = self.warm.binary_search_by(|x| (x.0, x.1).cmp(&(ckey, u32::MAX - 1))) {
            m.roll_impulse = self.warm[w].3;
        }
        self.transient.push(Contact { a: body as u32, b: NONE, key: ckey, manifold: m, friction, restitution });
    }

    /// Group external points by key and normal into manifolds of up to four points.
    fn group_ext(&mut self, body: usize, ext: &mut [ExtPoint]) {
        ext.sort_unstable_by_key(|x| (x.key, x.feature));
        let mut s = 0;
        while s < ext.len() {
            let key = ext[s].key;
            let mut e = s;
            while e < ext.len() && ext[e].key == key {
                e += 1;
            }
            // Cluster by normal within this key.
            let mut done = [false; 64];
            let n_pts = (e - s).min(64);
            for k0 in 0..n_pts {
                if done[k0] {
                    continue;
                }
                let n0 = ext[s + k0].normal;
                let mut buf = [RawPoint::default(); 16];
                let mut nb = 0;
                let (mut fr, mut re) = (0.0f32, 0.0f32);
                for k in k0..n_pts {
                    let p = ext[s + k];
                    if !done[k] && p.normal.dot(n0) > 0.995 {
                        done[k] = true;
                        if nb < 16 {
                            buf[nb] = RawPoint { point: p.point, separation: p.separation, id: p.feature };
                            nb += 1;
                        }
                        fr = fr.max(p.friction);
                        re = re.max(p.restitution);
                    }
                }
                let mut raw = RawManifold { normal: n0, ..Default::default() };
                narrow_reduce(&buf[..nb], n0, &mut raw);
                let fr = (self.bodies.friction[body] * fr).sqrt();
                let re = self.bodies.restitution[body].max(re);
                self.push_transient(body, key & !(TRANSIENT_BIT | PLANE_BIT), &raw, fr, re);
            }
            s = e;
        }
    }

    fn solve(&mut self, dt: f32) {
        let cfg = self.cfg;
        let n_sub = cfg.substeps.max(1);
        let h = dt / n_sub as f32;
        let inv_h = 1.0 / h;
        let hertz = cfg.contact_hertz.min(0.25 / h);
        let static_hz = (cfg.static_hertz_scale * hertz).min(0.5 / h);
        let (contact_soft, static_soft) = if cfg.soft_contacts {
            (Softness::new(hertz, cfg.contact_damping_ratio, h), Softness::new(static_hz, cfg.contact_damping_ratio, h))
        } else {
            (
                Softness::rigid(hertz, cfg.contact_damping_ratio, h, cfg.linear_slop),
                Softness::rigid(static_hz, cfg.contact_damping_ratio, h, cfg.linear_slop),
            )
        };

        // Dense solver bodies for the awake set; everything else maps to a static dummy.
        let b = &mut self.bodies;
        let n = b.awake.len();
        self.solver_bodies.clear();
        self.pos0.clear();
        self.rot0.clear();
        for k in 0..n {
            let i = b.awake[k] as usize;
            self.solver_index[i] = k as u32;
            b.impact_speed[i] = 0.0;
            b.touching[i] = 0;
            b.inv_inertia_world[i] = math::rotate_tensor(b.rot[i], b.inv_inertia_local[i]);
            self.solver_bodies.push(SolverBody {
                v: b.lin_vel[i],
                w: b.ang_vel[i],
                dp: Vec3::ZERO,
                dq: Quat::IDENTITY,
                inv_mass: b.inv_mass[i],
                inv_i: b.inv_inertia_world[i],
            });
            self.pos0.push(b.pos[i]);
            self.rot0.push(b.rot[i]);
        }
        let dummy = n;
        self.solver_bodies.push(SolverBody::STATIC);

        // Constraint order: contacts against static geometry first, then body-body contacts
        // bottom-up along gravity, so support propagates up a stack within one sweep.
        let up = if cfg.gravity.length_squared() > 0.0 { -cfg.gravity.normalize() } else { Vec3::Y };
        let height_key = |y: f32| -> u64 {
            let bits = y.to_bits();
            (if bits & 0x8000_0000 != 0 { !bits } else { bits | 0x8000_0000 }) as u64
        };
        self.order.clear();
        for (k, c) in self.transient.iter().enumerate() {
            let hk = height_key(b.pos[c.a as usize].dot(up));
            self.order.push((hk << 32 | k as u64, TRANSIENT_SRC | k as u32));
        }
        for (k, c) in self.pairs.iter().enumerate() {
            if !c.touching() {
                continue;
            }
            let (a, bb) = (c.a as usize, c.b as usize);
            let (sa, sb) = (sidx(&self.solver_index, a, dummy), sidx(&self.solver_index, bb, dummy));
            if sa == dummy && sb == dummy {
                continue;
            }
            let static_pair = sa == dummy || sb == dummy || b.inv_mass[a] == 0.0 || b.inv_mass[bb] == 0.0;
            let y = if static_pair {
                if b.inv_mass[a] == 0.0 { b.pos[bb].dot(up) } else { b.pos[a].dot(up) }
            } else {
                b.pos[a].dot(up).min(b.pos[bb].dot(up))
            };
            let class = if static_pair { 0u64 } else { 1u64 << 63 };
            let hk = if cfg.top_down { !height_key(y) } else { height_key(y) };
            self.order.push((class | (hk >> 1) << 32 | k as u64, k as u32));
        }
        self.order.sort_unstable_by_key(|e| e.0);
        self.constraints.clear();
        let mut points = 0u32;
        for oi in 0..self.order.len() {
            let src = self.order[oi].1;
            let (c, pa, pb, sa, sb) = if src & TRANSIENT_SRC != 0 {
                let c = &self.transient[(src & !TRANSIENT_SRC) as usize];
                let a = c.a as usize;
                (c, b.pos[a], Vec3::ZERO, sidx(&self.solver_index, a, dummy), dummy)
            } else {
                let c = &self.pairs[src as usize];
                let (a, bb) = (c.a as usize, c.b as usize);
                (c, b.pos[a], b.pos[bb], sidx(&self.solver_index, a, dummy), sidx(&self.solver_index, bb, dummy))
            };
            points += c.manifold.count as u32;
            contact::prepare(
                c,
                src,
                PrepBody { index: sa as u32, pos: pa },
                PrepBody { index: sb as u32, pos: pb },
                &self.solver_bodies,
                contact_soft,
                static_soft,
                cfg.patch_friction,
                cfg.rolling_resistance,
                &mut self.constraints,
            );
        }
        self.stats.manifolds = self.constraints.len() as u32;
        self.stats.contact_points = points;

        // Substeps.
        let g = cfg.gravity;
        let max_w = cfg.max_angular_speed;
        let max_v = cfg.max_linear_speed;
        for sub in 0..n_sub {
            let rot = if cfg.alternate { sub } else { 0 };
            for k in 0..n {
                let i = b.awake[k] as usize;
                if b.kind[i] != BodyKind::Dynamic {
                    continue;
                }
                let sbody = &mut self.solver_bodies[k];
                let q = (sbody.dq * self.rot0[k]).normalize();
                let mut v = sbody.v + g * (b.gravity_scale[i] * h);
                let mut w = math::gyroscopic_step(q, sbody.w, b.inertia_local[i], h);
                v *= 1.0 / (1.0 + h * b.lin_damping[i]);
                w *= 1.0 / (1.0 + h * b.ang_damping[i]);
                let vl = v.length();
                if vl > max_v {
                    v *= max_v / vl;
                }
                let wl = w.length();
                if wl > max_w {
                    w *= max_w / wl;
                }
                sbody.v = v;
                sbody.w = w;
            }
            contact::warm_start(&self.constraints, &mut self.solver_bodies, dummy);
            for it in 0..cfg.iterations.max(1) {
                let pass = sub * cfg.iterations.max(1) + it;
                let f = if cfg.alternate { pass } else { 0 };
                let rc = cfg.alternate_constraints && pass % 2 == 1;
                contact::solve(&mut self.constraints, &mut self.solver_bodies, dummy, inv_h, true, cfg.max_push_velocity, rc, f);
            }
            for sbody in &mut self.solver_bodies[..n] {
                sbody.dp += sbody.v * h;
                sbody.dq = rot_delta(sbody.dq, sbody.w * h);
            }
            for it in 0..cfg.relax_iterations {
                contact::solve(&mut self.constraints, &mut self.solver_bodies, dummy, inv_h, false, cfg.max_push_velocity, cfg.symmetric, rot + it + 2);
            }
        }
        contact::restitution(&mut self.constraints, &mut self.solver_bodies, dummy, cfg.restitution_threshold);

        // Store impulses and write back.
        for con in &self.constraints {
            let approach = contact::max_approach(con);
            let (ia, ib) = contact::bodies_of(con);
            for s in [ia, ib] {
                if (s as usize) < n {
                    let i = b.awake[s as usize] as usize;
                    b.impact_speed[i] = b.impact_speed[i].max(approach);
                    b.touching[i] = b.touching[i].saturating_add(1);
                }
            }
            if con.src & TRANSIENT_SRC != 0 {
                let k = (con.src & !TRANSIENT_SRC) as usize;
                contact::store_impulses(con, &mut self.transient[k].manifold);
            } else {
                contact::store_impulses(con, &mut self.pairs[con.src as usize].manifold);
            }
        }
        for k in 0..n {
            let i = b.awake[k] as usize;
            let s = &self.solver_bodies[k];
            b.pos[i] = self.pos0[k] + s.dp;
            b.rot[i] = (s.dq * self.rot0[k]).normalize();
            b.lin_vel[i] = s.v;
            b.ang_vel[i] = s.w;
            b.inv_inertia_world[i] = math::rotate_tensor(b.rot[i], b.inv_inertia_local[i]);
            self.solver_index[i] = NONE;
        }
    }

    fn update_islands(&mut self, dt: f32) {
        let cfg = self.cfg;
        let b = &mut self.bodies;
        let n = b.awake.len();
        if n == 0 {
            return;
        }
        let (lin2, ang2) = (cfg.sleep_linear * cfg.sleep_linear, cfg.sleep_angular * cfg.sleep_angular);
        // Anchor tolerance: the distance a body at the sleep speed covers in `time_to_sleep`.
        let anchor_lin = cfg.sleep_linear * cfg.time_to_sleep;
        let anchor_lin2 = anchor_lin * anchor_lin;
        let anchor_cos = (0.5 * cfg.sleep_angular * cfg.time_to_sleep).cos();
        for k in 0..n {
            let i = b.awake[k] as usize;
            if b.kind[i] != BodyKind::Dynamic {
                continue;
            }
            // A body is sleepy when it is slow, or when it has stayed near its sleep anchor
            // (a body wedged between contacts can keep a small solver velocity that the
            // push-out cancels every step without the body actually going anywhere).
            if b.sleep_time[i] == 0.0 {
                b.sleep_pos[i] = b.pos[i];
                b.sleep_rot[i] = b.rot[i];
            }
            let slow = b.lin_vel[i].length_squared() <= lin2 && b.ang_vel[i].length_squared() <= ang2;
            let near = b.pos[i].distance_squared(b.sleep_pos[i]) <= anchor_lin2
                && b.rot[i].dot(b.sleep_rot[i]).abs() >= anchor_cos;
            if near || slow {
                b.sleep_time[i] += dt;
                if !near {
                    b.sleep_pos[i] = b.pos[i];
                    b.sleep_rot[i] = b.rot[i];
                }
            } else {
                b.sleep_time[i] = 0.0;
            }
        }
        if !cfg.enable_sleep {
            return;
        }
        self.uf.reset(n);
        for c in &self.pairs {
            if !c.touching() {
                continue;
            }
            let (a, bb) = (c.a as usize, c.b as usize);
            if b.kind[a] != BodyKind::Dynamic || b.kind[bb] != BodyKind::Dynamic {
                continue;
            }
            let (sa, sb) = (b.awake_slot[a], b.awake_slot[bb]);
            if sa != NONE && sb != NONE {
                self.uf.union(sa, sb);
            }
        }
        // Minimum sleep time per island root; kinematic bodies keep their island awake.
        self.island_min.clear();
        self.island_min.resize(n, f32::MAX);
        self.island_census.clear();
        self.island_census.resize(n, (0, 0, false));
        for k in 0..n {
            let i = b.awake[k] as usize;
            let r = self.uf.find(k as u32) as usize;
            let dynamic = b.kind[i] == BodyKind::Dynamic;
            let t = if dynamic { b.sleep_time[i] } else { 0.0 };
            self.island_min[r] = self.island_min[r].min(t);
            let c = &mut self.island_census[r];
            c.0 += 1;
            c.1 += (t < cfg.time_to_sleep) as u32;
            c.2 |= !dynamic;
        }
        // Collect members of sleepy islands as (root, body) in awake order. A large island
        // (rubble pile) in which only a few bodies still jitter sleeps partially: its quiet
        // members go to sleep and act as static ground for the restless ones, which no longer
        // keep thousands of settled bodies awake. A sleeping body is only woken again by a new
        // touch, a fast neighbour (see `update_pairs`), a lost support or the API.
        self.island_order.clear();
        for k in 0..n {
            let r = self.uf.find(k as u32);
            let i = b.awake[k] as usize;
            let (count, restless, kinematic) = self.island_census[r as usize];
            let whole = self.island_min[r as usize] >= cfg.time_to_sleep;
            let partial = !kinematic
                && count >= PARTIAL_SLEEP_MIN_ISLAND
                && restless * PARTIAL_SLEEP_RESTLESS_RATIO <= count
                && b.sleep_time[i] >= cfg.time_to_sleep;
            if whole || partial {
                self.island_order.push((r, b.awake[k]));
            }
        }
        if self.island_order.is_empty() {
            return;
        }
        // Stable sort keeps awake order inside an island.
        self.island_order.sort_by_key(|e| e.0);
        let mut s = 0;
        while s < self.island_order.len() {
            let r = self.island_order[s].0;
            let mut e = s;
            self.island_members.clear();
            while e < self.island_order.len() && self.island_order[e].0 == r {
                self.island_members.push(self.island_order[e].1);
                e += 1;
            }
            let id = self.islands.create(&self.island_members);
            for &m in &self.island_members {
                let m = m as usize;
                b.sleep_island[m] = id;
                b.lin_vel[m] = Vec3::ZERO;
                b.ang_vel[m] = Vec3::ZERO;
                b.remove_awake(m);
            }
            s = e;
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

#[inline]
fn sidx(index: &[u32], i: usize, dummy: usize) -> usize {
    let s = index[i];
    if s == NONE {
        dummy
    } else {
        s as usize
    }
}

#[inline]
fn narrow_reduce(pts: &[RawPoint], n: Vec3, m: &mut RawManifold) {
    narrow::reduce_points(pts, n, m);
}
