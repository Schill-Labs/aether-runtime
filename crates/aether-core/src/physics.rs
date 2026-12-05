//! Pure-Rust 3D rigid-body physics engine with sphere, box, capsule, and plane colliders,
//! impulse resolution (restitution + Coulomb friction), exact analytic 3D raycasts,
//! spatial sphere overlaps, and trigger enter/exit events.

use crate::physics_ext::{ConvexHullCollider, TriMeshCollider};
use glam::Vec3;
use rayon::prelude::*;
use std::collections::HashSet;

const PARALLEL_PHYSICS_THRESHOLD: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyType {
    Dynamic,
    Kinematic,
    Static,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Collider {
    Sphere { radius: f32 },
    Box { half_extents: [f32; 3] },
    Capsule { radius: f32, half_height: f32 },
    Plane { normal: [f32; 3], offset: f32 },
}

#[derive(Clone, Debug)]
pub struct RigidBody {
    pub id: u32,
    pub body_type: BodyType,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub mass: f32,
    pub inv_mass: f32,
    pub restitution: f32,
    pub friction: f32,
    pub linear_damping: f32,
    pub collider: Collider,
    pub is_trigger: bool,
}

impl RigidBody {
    pub fn dynamic(id: u32, position: [f32; 3], mass: f32, collider: Collider) -> Self {
        let m = mass.max(1.0e-4);
        Self {
            id,
            body_type: BodyType::Dynamic,
            position,
            velocity: [0.0; 3],
            mass: m,
            inv_mass: 1.0 / m,
            restitution: 0.35,
            friction: 0.45,
            linear_damping: 0.02,
            collider,
            is_trigger: false,
        }
    }

    pub fn static_body(id: u32, position: [f32; 3], collider: Collider) -> Self {
        Self {
            id,
            body_type: BodyType::Static,
            position,
            velocity: [0.0; 3],
            mass: 0.0,
            inv_mass: 0.0,
            restitution: 0.35,
            friction: 0.5,
            linear_damping: 0.0,
            collider,
            is_trigger: false,
        }
    }

    pub fn kinematic(id: u32, position: [f32; 3], collider: Collider) -> Self {
        Self {
            id,
            body_type: BodyType::Kinematic,
            position,
            velocity: [0.0; 3],
            mass: 0.0,
            inv_mass: 0.0,
            restitution: 0.2,
            friction: 0.4,
            linear_damping: 0.0,
            collider,
            is_trigger: false,
        }
    }

    fn effective_aabb(&self) -> (Vec3, Vec3) {
        let p = Vec3::from_array(self.position);
        match self.collider {
            Collider::Sphere { radius } => {
                let r = Vec3::splat(radius.max(0.0));
                (p - r, p + r)
            }
            Collider::Box { half_extents } => {
                let h = Vec3::from_array(half_extents).abs();
                (p - h, p + h)
            }
            Collider::Capsule {
                radius,
                half_height,
            } => {
                let h = Vec3::new(radius.max(0.0), radius.max(0.0) + half_height.max(0.0), radius.max(0.0));
                (p - h, p + h)
            }
            Collider::Plane { .. } => (Vec3::splat(-1.0e6), Vec3::splat(1.0e6)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RaycastHit {
    pub body_id: u32,
    pub distance: f32,
    pub point: [f32; 3],
    pub normal: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerKind {
    Enter,
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TriggerEvent {
    pub trigger_id: u32,
    pub other_id: u32,
    pub kind: TriggerKind,
}

#[derive(Clone, Copy, Debug)]
struct Contact {
    normal: Vec3, // points from A toward B
    penetration: f32,
}

#[derive(Clone, Copy, Debug)]
struct FlatBvhNode {
    min: Vec3,
    max: Vec3,
    left: u32,
    right: u32,
    start: u32,
    count: u32,
}

#[derive(Clone, Debug, Default)]
struct AabbBvh {
    nodes: Vec<FlatBvhNode>,
    indices: Vec<usize>,
}

impl AabbBvh {
    fn build(&mut self, aabbs: &[(Vec3, Vec3)], active: &[usize]) {
        self.nodes.clear();
        self.indices.clear();
        if active.is_empty() {
            return;
        }
        self.indices.extend_from_slice(active);
        let len = self.indices.len();
        self.nodes.reserve(len * 2);
        self.build_node(aabbs, 0, len);
    }

    fn build_node(&mut self, aabbs: &[(Vec3, Vec3)], start: usize, count: usize) -> u32 {
        let mut min = aabbs[self.indices[start]].0;
        let mut max = aabbs[self.indices[start]].1;
        for &idx in &self.indices[start + 1..start + count] {
            min = min.min(aabbs[idx].0);
            max = max.max(aabbs[idx].1);
        }
        let node_idx = self.nodes.len() as u32;
        if count <= 4 {
            self.nodes.push(FlatBvhNode {
                min,
                max,
                left: u32::MAX,
                right: u32::MAX,
                start: start as u32,
                count: count as u32,
            });
            return node_idx;
        }
        let ext = max - min;
        let axis = if ext.x >= ext.y && ext.x >= ext.z {
            0
        } else if ext.y >= ext.z {
            1
        } else {
            2
        };
        let slice = &mut self.indices[start..start + count];
        let mid = count / 2;
        slice.select_nth_unstable_by(mid, |&a, &b| {
            let ca = 0.5 * (aabbs[a].0[axis] + aabbs[a].1[axis]);
            let cb = 0.5 * (aabbs[b].0[axis] + aabbs[b].1[axis]);
            ca.total_cmp(&cb)
        });
        self.nodes.push(FlatBvhNode {
            min,
            max,
            left: u32::MAX,
            right: u32::MAX,
            start: 0,
            count: 0,
        });
        let left = self.build_node(aabbs, start, mid);
        let right = self.build_node(aabbs, start + mid, count - mid);
        self.nodes[node_idx as usize].left = left;
        self.nodes[node_idx as usize].right = right;
        node_idx
    }

    fn query_aabb(&self, qmin: Vec3, qmax: Vec3, out: &mut Vec<usize>) {
        out.clear();
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = [0u32; 64];
        let mut sp = 1usize;
        stack[0] = 0;
        while sp > 0 {
            sp -= 1;
            let n = &self.nodes[stack[sp] as usize];
            if n.max.x < qmin.x
                || n.min.x > qmax.x
                || n.max.y < qmin.y
                || n.min.y > qmax.y
                || n.max.z < qmin.z
                || n.min.z > qmax.z
            {
                continue;
            }
            if n.count > 0 {
                let s = n.start as usize;
                let e = s + n.count as usize;
                out.extend_from_slice(&self.indices[s..e]);
            } else if sp + 2 <= stack.len() {
                stack[sp] = n.left;
                stack[sp + 1] = n.right;
                sp += 2;
            }
        }
    }

    fn query_ray(&self, origin: Vec3, rd: Vec3, max_t: f32, out: &mut Vec<usize>) {
        out.clear();
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = [0u32; 64];
        let mut sp = 1usize;
        stack[0] = 0;
        while sp > 0 {
            sp -= 1;
            let n = &self.nodes[stack[sp] as usize];
            if !aabb_intersects_ray_safe(n.min, n.max, origin, rd, max_t) {
                continue;
            }
            if n.count > 0 {
                let s = n.start as usize;
                let e = s + n.count as usize;
                out.extend_from_slice(&self.indices[s..e]);
            } else if sp + 2 <= stack.len() {
                stack[sp] = n.left;
                stack[sp + 1] = n.right;
                sp += 2;
            }
        }
    }
}

#[inline]
fn aabb_intersects_ray_safe(min: Vec3, max: Vec3, origin: Vec3, rd: Vec3, max_t: f32) -> bool {
    let mut tmin = 0.0f32;
    let mut tmax = max_t;
    for axis in 0..3 {
        let d = rd[axis];
        let o = origin[axis];
        if d.abs() <= 1.0e-8 {
            if o < min[axis] || o > max[axis] {
                return false;
            }
        } else {
            let inv = 1.0 / d;
            let mut t1 = (min[axis] - o) * inv;
            let mut t2 = (max[axis] - o) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax || tmin.is_nan() || tmax.is_nan() {
                return false;
            }
        }
    }
    tmax >= tmin
}

#[derive(Clone, Debug)]
pub struct TriMeshEntry {
    pub id: u32,
    pub restitution: f32,
    pub friction: f32,
    pub bounds: (Vec3, Vec3),
    pub collider: TriMeshCollider,
}

#[derive(Clone, Debug)]
pub struct ConvexHullEntry {
    pub id: u32,
    pub position: [f32; 3],
    pub restitution: f32,
    pub friction: f32,
    pub world_bounds: (Vec3, Vec3),
    pub collider: ConvexHullCollider,
}

#[derive(Clone, Debug)]
pub struct PhysicsWorld {
    pub gravity: [f32; 3],
    pub parallel_threshold: usize,
    bodies: Vec<RigidBody>,
    bvh: AabbBvh,
    plane_indices: Vec<usize>,
    body_aabbs: Vec<(Vec3, Vec3)>,
    trimeshes: Vec<TriMeshEntry>,
    convex_hulls: Vec<ConvexHullEntry>,
    active_triggers: HashSet<(u32, u32)>,
    last_trigger_events: Vec<TriggerEvent>,
    last_contacts: usize,
}

impl Default for PhysicsWorld {
    fn default() -> Self {
        Self::new([0.0, -9.81, 0.0])
    }
}

impl PhysicsWorld {
    pub fn new(gravity: [f32; 3]) -> Self {
        Self {
            gravity,
            parallel_threshold: PARALLEL_PHYSICS_THRESHOLD,
            bodies: Vec::new(),
            bvh: AabbBvh::default(),
            plane_indices: Vec::new(),
            body_aabbs: Vec::new(),
            trimeshes: Vec::new(),
            convex_hulls: Vec::new(),
            active_triggers: HashSet::new(),
            last_trigger_events: Vec::new(),
            last_contacts: 0,
        }
    }

    pub fn add_body(&mut self, body: RigidBody) -> u32 {
        let id = body.id;
        let aabb = body.effective_aabb();
        let idx = self.bodies.len();
        if matches!(body.collider, Collider::Plane { .. }) {
            self.plane_indices.push(idx);
        }
        self.bodies.push(body);
        self.body_aabbs.push(aabb);
        let finite: Vec<usize> = (0..self.bodies.len())
            .filter(|i| !matches!(self.bodies[*i].collider, Collider::Plane { .. }))
            .collect();
        self.bvh.build(&self.body_aabbs, &finite);
        id
    }

    pub fn remove_body(&mut self, id: u32) -> bool {
        let Some(pos) = self.bodies.iter().position(|b| b.id == id) else {
            return false;
        };
        self.bodies.remove(pos);
        self.body_aabbs.remove(pos);
        self.plane_indices.clear();
        let mut finite = Vec::with_capacity(self.bodies.len());
        for (i, b) in self.bodies.iter().enumerate() {
            if matches!(b.collider, Collider::Plane { .. }) {
                self.plane_indices.push(i);
            } else {
                finite.push(i);
            }
        }
        self.bvh.build(&self.body_aabbs, &finite);
        self.active_triggers.retain(|&(a, b)| a != id && b != id);
        true
    }

    pub fn add_trimesh(&mut self, id: u32, mesh: TriMeshCollider) -> u32 {
        let bounds = mesh.bounds().unwrap_or((Vec3::ZERO, Vec3::ZERO));
        self.trimeshes.push(TriMeshEntry {
            id,
            restitution: 0.35,
            friction: 0.5,
            bounds,
            collider: mesh,
        });
        id
    }

    pub fn add_convex_hull(
        &mut self,
        id: u32,
        position: [f32; 3],
        hull: ConvexHullCollider,
    ) -> u32 {
        let (lmin, lmax) = hull.aabb();
        let p = Vec3::from_array(position);
        self.convex_hulls.push(ConvexHullEntry {
            id,
            position,
            restitution: 0.35,
            friction: 0.5,
            world_bounds: (lmin + p, lmax + p),
            collider: hull,
        });
        id
    }

    pub fn trimeshes(&self) -> &[TriMeshEntry] {
        &self.trimeshes
    }

    pub fn convex_hulls(&self) -> &[ConvexHullEntry] {
        &self.convex_hulls
    }

    pub fn clear(&mut self) {
        self.bodies.clear();
        self.bvh.nodes.clear();
        self.bvh.indices.clear();
        self.plane_indices.clear();
        self.body_aabbs.clear();
        self.trimeshes.clear();
        self.convex_hulls.clear();
        self.active_triggers.clear();
        self.last_trigger_events.clear();
        self.last_contacts = 0;
    }

    pub fn bodies(&self) -> &[RigidBody] {
        &self.bodies
    }

    pub fn body(&self, id: u32) -> Option<&RigidBody> {
        self.bodies.iter().find(|b| b.id == id)
    }

    pub fn body_mut(&mut self, id: u32) -> Option<&mut RigidBody> {
        self.bodies.iter_mut().find(|b| b.id == id)
    }

    pub fn last_contacts(&self) -> usize {
        self.last_contacts
    }

    pub fn trigger_events(&self) -> &[TriggerEvent] {
        &self.last_trigger_events
    }

    /// Advance the simulation by `dt` seconds with semi-implicit Euler integration,
    /// flat BVH broadphase filtering, narrowphase collision detection, and deterministic impulse resolution.
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let g = Vec3::from_array(self.gravity);
        let n = self.bodies.len();
        let use_par = n >= self.parallel_threshold;

        let integrate_one = |body: &mut RigidBody| match body.body_type {
            BodyType::Dynamic => {
                let damp = (1.0 - body.linear_damping.clamp(0.0, 1.0) * dt).max(0.0);
                let mut v = (Vec3::from_array(body.velocity) + g * dt) * damp;
                if !v.is_finite() {
                    v = Vec3::ZERO;
                }
                let p = Vec3::from_array(body.position) + v * dt;
                body.velocity = v.to_array();
                body.position = p.to_array();
            }
            BodyType::Kinematic => {
                let v = Vec3::from_array(body.velocity);
                let p = Vec3::from_array(body.position) + v * dt;
                body.position = p.to_array();
            }
            BodyType::Static => {}
        };

        if use_par {
            self.bodies.par_iter_mut().for_each(integrate_one);
        } else {
            self.bodies.iter_mut().for_each(integrate_one);
        }

        // Recompute AABBs and rebuild flat BVH over finite-bounds bodies (excluding infinite Planes).
        if use_par {
            self.body_aabbs = self.bodies.par_iter().map(|b| b.effective_aabb()).collect();
        } else {
            self.body_aabbs.clear();
            self.body_aabbs.extend(self.bodies.iter().map(|b| b.effective_aabb()));
        }
        self.plane_indices.clear();
        let mut finite_indices = Vec::with_capacity(n);
        for (idx, body) in self.bodies.iter().enumerate() {
            if matches!(body.collider, Collider::Plane { .. }) {
                self.plane_indices.push(idx);
            } else {
                finite_indices.push(idx);
            }
        }
        self.bvh.build(&self.body_aabbs, &finite_indices);

        // Parallel BVH candidate query + narrowphase contact collection, sorted deterministically by (i, j).
        let bodies_ref = &self.bodies;
        let aabbs_ref = &self.body_aabbs;
        let bvh_ref = &self.bvh;
        let planes_ref = &self.plane_indices;

        let collect_for_finite = |&i: &usize| -> Vec<(usize, usize, Contact)> {
            let mut local = Vec::new();
            let mut candidates = Vec::new();
            let (min_a, max_a) = aabbs_ref[i];
            bvh_ref.query_aabb(min_a, max_a, &mut candidates);
            for &j in &candidates {
                if j <= i {
                    continue;
                }
                let inv_a = bodies_ref[i].inv_mass;
                let inv_b = bodies_ref[j].inv_mass;
                let any_trigger = bodies_ref[i].is_trigger || bodies_ref[j].is_trigger;
                if inv_a == 0.0 && inv_b == 0.0 && !any_trigger {
                    continue;
                }
                if let Some(contact) = detect_contact(&bodies_ref[i], &bodies_ref[j]) {
                    local.push((i, j, contact));
                }
            }
            for &p_idx in planes_ref {
                let (a, b) = if i < p_idx { (i, p_idx) } else { (p_idx, i) };
                let inv_a = bodies_ref[a].inv_mass;
                let inv_b = bodies_ref[b].inv_mass;
                let any_trigger = bodies_ref[a].is_trigger || bodies_ref[b].is_trigger;
                if inv_a == 0.0 && inv_b == 0.0 && !any_trigger {
                    continue;
                }
                if let Some(contact) = detect_contact(&bodies_ref[a], &bodies_ref[b]) {
                    local.push((a, b, contact));
                }
            }
            local
        };

        let mut pair_contacts: Vec<(usize, usize, Contact)> = if use_par {
            finite_indices
                .par_iter()
                .flat_map(collect_for_finite)
                .collect()
        } else {
            finite_indices
                .iter()
                .flat_map(collect_for_finite)
                .collect()
        };
        pair_contacts.sort_unstable_by_key(|c| (c.0, c.1));

        let mut next_triggers = HashSet::new();
        let mut contacts = 0usize;

        for (i, j, contact) in pair_contacts {
            contacts += 1;
            let any_trigger = self.bodies[i].is_trigger || self.bodies[j].is_trigger;
            if any_trigger {
                if self.bodies[i].is_trigger {
                    next_triggers.insert((self.bodies[i].id, self.bodies[j].id));
                }
                if self.bodies[j].is_trigger {
                    next_triggers.insert((self.bodies[j].id, self.bodies[i].id));
                }
                continue;
            }

            let inv_a = self.bodies[i].inv_mass;
            let inv_b = self.bodies[j].inv_mass;
            let inv_sum = inv_a + inv_b;
            if inv_sum <= 0.0 {
                continue;
            }
            // Positional correction (Baumgarte-style slop to avoid jitter).
            let corr_mag = (contact.penetration - 1.0e-4).max(0.0) * 0.8 / inv_sum;
            let corr = contact.normal * corr_mag;
            let mut pa = Vec3::from_array(self.bodies[i].position);
            let mut pb = Vec3::from_array(self.bodies[j].position);
            pa -= corr * inv_a;
            pb += corr * inv_b;
            self.bodies[i].position = pa.to_array();
            self.bodies[j].position = pb.to_array();

            // Velocity impulse resolution (restitution + Coulomb friction).
            let mut va = Vec3::from_array(self.bodies[i].velocity);
            let mut vb = Vec3::from_array(self.bodies[j].velocity);
            let rv = vb - va;
            let vn = rv.dot(contact.normal);
            if vn < 0.0 {
                let e = self.bodies[i].restitution.min(self.bodies[j].restitution);
                let jn = -(1.0 + e) * vn / inv_sum;
                let impulse = contact.normal * jn;
                va -= impulse * inv_a;
                vb += impulse * inv_b;

                let rv_after = vb - va;
                let tangent = rv_after - contact.normal * rv_after.dot(contact.normal);
                let t_len = tangent.length();
                if t_len > 1.0e-5 {
                    let t_dir = tangent / t_len;
                    let mu = (self.bodies[i].friction * self.bodies[j].friction).sqrt();
                    let jt = (-rv_after.dot(t_dir) / inv_sum).clamp(-jn * mu, jn * mu);
                    let f_imp = t_dir * jt;
                    va -= f_imp * inv_a;
                    vb += f_imp * inv_b;
                }
                self.bodies[i].velocity = va.to_array();
                self.bodies[j].velocity = vb.to_array();
            }
        }

        // Resolve dynamic bodies against registered static TriMeshColliders & ConvexHullColliders.
        if !self.trimeshes.is_empty() || !self.convex_hulls.is_empty() {
            for idx in &finite_indices {
                if self.bodies[*idx].body_type != BodyType::Dynamic || self.bodies[*idx].is_trigger {
                    continue;
                }
                let (bmin, bmax) = self.body_aabbs[*idx];
                for mesh in &self.trimeshes {
                    let (mmin, mmax) = mesh.bounds;
                    if bmax.x < mmin.x
                        || bmin.x > mmax.x
                        || bmax.y < mmin.y
                        || bmin.y > mmax.y
                        || bmax.z < mmin.z
                        || bmin.z > mmax.z
                    {
                        continue;
                    }
                    let p = Vec3::from_array(self.bodies[*idx].position);
                    let (push, opt_n) = match self.bodies[*idx].collider {
                        Collider::Sphere { radius } => {
                            let push = mesh.collider.resolve_sphere(p, radius);
                            let n = if push.length_squared() > 1e-10 {
                                Some(push.normalize())
                            } else {
                                None
                            };
                            (push, n)
                        }
                        Collider::Capsule {
                            radius,
                            half_height,
                        } => mesh.collider.resolve_capsule(
                            p - Vec3::Y * half_height,
                            p + Vec3::Y * half_height,
                            radius,
                        ),
                        Collider::Box { half_extents } => {
                            let r = Vec3::from_array(half_extents).abs().min_element().max(0.05);
                            let push = mesh.collider.resolve_sphere(p, r);
                            let n = if push.length_squared() > 1e-10 {
                                Some(push.normalize())
                            } else {
                                None
                            };
                            (push, n)
                        }
                        Collider::Plane { .. } => (Vec3::ZERO, None),
                    };
                    if let Some(normal) = opt_n {
                        if push.length_squared() > 1e-10 {
                            contacts += 1;
                            resolve_static_surface(
                                &mut self.bodies[*idx],
                                push,
                                normal,
                                mesh.restitution,
                                mesh.friction,
                            );
                        }
                    }
                }
                for hull in &self.convex_hulls {
                    let (hmin, hmax) = hull.world_bounds;
                    if bmax.x < hmin.x
                        || bmin.x > hmax.x
                        || bmax.y < hmin.y
                        || bmin.y > hmax.y
                        || bmax.z < hmin.z
                        || bmin.z > hmax.z
                    {
                        continue;
                    }
                    let p = Vec3::from_array(self.bodies[*idx].position) - Vec3::from_array(hull.position);
                    let res = match self.bodies[*idx].collider {
                        Collider::Sphere { radius } => hull.collider.resolve_sphere(p, radius),
                        Collider::Capsule {
                            radius,
                            half_height,
                        } => hull.collider.resolve_capsule(
                            p - Vec3::Y * half_height,
                            p + Vec3::Y * half_height,
                            radius,
                        ),
                        Collider::Box { half_extents } => {
                            let r = Vec3::from_array(half_extents).abs().min_element().max(0.05);
                            hull.collider.resolve_sphere(p, r)
                        }
                        Collider::Plane { .. } => None,
                    };
                    if let Some((push, normal)) = res {
                        if push.length_squared() > 1e-10 {
                            contacts += 1;
                            resolve_static_surface(
                                &mut self.bodies[*idx],
                                push,
                                normal,
                                hull.restitution,
                                hull.friction,
                            );
                        }
                    }
                }
            }
        }

        self.last_contacts = contacts;
        self.last_trigger_events.clear();
        for &pair in &next_triggers {
            if !self.active_triggers.contains(&pair) {
                self.last_trigger_events.push(TriggerEvent {
                    trigger_id: pair.0,
                    other_id: pair.1,
                    kind: TriggerKind::Enter,
                });
            }
        }
        for &pair in &self.active_triggers {
            if !next_triggers.contains(&pair) {
                self.last_trigger_events.push(TriggerEvent {
                    trigger_id: pair.0,
                    other_id: pair.1,
                    kind: TriggerKind::Exit,
                });
            }
        }
        self.active_triggers = next_triggers;
    }

    /// Exact analytic 3D raycast accelerated by the flat BVH, plus registered TriMesh and ConvexHull colliders.
    pub fn raycast(&self, origin: [f32; 3], direction: [f32; 3], max_dist: f32) -> Option<RaycastHit> {
        self.raycast_internal(origin, direction, max_dist, 0.0, false, false)
    }

    /// Raycast with minimum hit distance, optional trigger exclusion, and ray-opposing normal orientation.
    pub fn raycast_filtered(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_dist: f32,
        min_dist: f32,
        ignore_triggers: bool,
    ) -> Option<RaycastHit> {
        self.raycast_internal(origin, direction, max_dist, min_dist, ignore_triggers, true)
    }

    fn raycast_internal(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_dist: f32,
        min_dist: f32,
        ignore_triggers: bool,
        orient_against_ray: bool,
    ) -> Option<RaycastHit> {
        let ro = Vec3::from_array(origin);
        let raw_dir = Vec3::from_array(direction);
        if !ro.is_finite() || !raw_dir.is_finite() || !max_dist.is_finite() || !min_dist.is_finite() {
            return None;
        }
        let rd = raw_dir.try_normalize()?;
        if !rd.is_finite() {
            return None;
        }
        if orient_against_ray && max_dist <= min_dist {
            return None;
        }
        let mut best: Option<RaycastHit> = None;
        let mut best_t = max_dist.max(0.0);
        let accept_t = |t: f32, cur_best: f32| -> bool {
            if orient_against_ray {
                t > min_dist && t <= cur_best
            } else {
                t >= min_dist && t <= cur_best
            }
        };
        let finalize_normal = |n: Vec3| -> Vec3 {
            if orient_against_ray {
                let mut out = n.normalize_or_zero();
                if out.length_squared() < 0.5 {
                    out = -rd;
                } else if out.dot(rd) > 0.0 {
                    out = -out;
                }
                out
            } else {
                n
            }
        };

        let mut candidates = Vec::new();
        self.bvh.query_ray(ro, rd, best_t, &mut candidates);
        for &idx in &candidates {
            let body = &self.bodies[idx];
            if ignore_triggers && body.is_trigger {
                continue;
            }
            if let Some((t, normal)) = raycast_body(ro, rd, best_t, body) {
                if accept_t(t, best_t) {
                    best_t = t;
                    best = Some(RaycastHit {
                        body_id: body.id,
                        distance: t,
                        point: (ro + rd * t).to_array(),
                        normal: finalize_normal(normal).to_array(),
                    });
                }
            }
        }
        for &idx in &self.plane_indices {
            let body = &self.bodies[idx];
            if ignore_triggers && body.is_trigger {
                continue;
            }
            if let Some((t, normal)) = raycast_body(ro, rd, best_t, body) {
                if accept_t(t, best_t) {
                    best_t = t;
                    best = Some(RaycastHit {
                        body_id: body.id,
                        distance: t,
                        point: (ro + rd * t).to_array(),
                        normal: finalize_normal(normal).to_array(),
                    });
                }
            }
        }
        for mesh in &self.trimeshes {
            if let Some(hit) = mesh.collider.raycast(ro, rd, best_t) {
                if accept_t(hit.distance, best_t) {
                    best_t = hit.distance;
                    best = Some(RaycastHit {
                        body_id: mesh.id,
                        distance: hit.distance,
                        point: hit.point.to_array(),
                        normal: finalize_normal(hit.normal).to_array(),
                    });
                }
            }
        }
        for hull in &self.convex_hulls {
            let hp = Vec3::from_array(hull.position);
            if let Some((t, normal)) = hull.collider.raycast(ro - hp, rd, best_t) {
                if accept_t(t, best_t) {
                    best_t = t;
                    best = Some(RaycastHit {
                        body_id: hull.id,
                        distance: t,
                        point: (ro + rd * t).to_array(),
                        normal: finalize_normal(normal).to_array(),
                    });
                }
            }
        }
        best
    }

    /// Return IDs of all bodies (including TriMesh and ConvexHull colliders) overlapping a query sphere.
    pub fn overlap_sphere(&self, center: [f32; 3], radius: f32) -> Vec<u32> {
        let r = radius.max(0.0);
        let c = Vec3::from_array(center);
        let probe = RigidBody::static_body(u32::MAX, center, Collider::Sphere { radius: r });
        let mut out = Vec::new();
        let mut candidates = Vec::new();
        self.bvh.query_aabb(c - Vec3::splat(r), c + Vec3::splat(r), &mut candidates);
        for &idx in &candidates {
            let b = &self.bodies[idx];
            if detect_contact(&probe, b).is_some() {
                out.push(b.id);
            }
        }
        for &idx in &self.plane_indices {
            let b = &self.bodies[idx];
            if detect_contact(&probe, b).is_some() {
                out.push(b.id);
            }
        }
        for mesh in &self.trimeshes {
            if mesh.collider.resolve_sphere(c, r).length_squared() > 1e-10 {
                out.push(mesh.id);
            }
        }
        for hull in &self.convex_hulls {
            let hp = Vec3::from_array(hull.position);
            if hull.collider.resolve_sphere(c - hp, r).is_some() {
                out.push(hull.id);
            }
        }
        out
    }
}

fn resolve_static_surface(
    body: &mut RigidBody,
    push: Vec3,
    normal: Vec3,
    surf_restitution: f32,
    surf_friction: f32,
) {
    let mut p = Vec3::from_array(body.position);
    p += push;
    body.position = p.to_array();

    let mut v = Vec3::from_array(body.velocity);
    let vn = v.dot(normal);
    if vn < 0.0 {
        let e = body.restitution.min(surf_restitution);
        let jn = -(1.0 + e) * vn;
        v += normal * jn;
        let tangent = v - normal * v.dot(normal);
        let t_len = tangent.length();
        if t_len > 1.0e-5 {
            let t_dir = tangent / t_len;
            let mu = (body.friction * surf_friction).sqrt();
            let jt = (-v.dot(t_dir)).clamp(-jn * mu, jn * mu);
            v += t_dir * jt;
        }
        body.velocity = v.to_array();
    }
}

fn closest_point_on_aabb(p: Vec3, center: Vec3, half: Vec3) -> Vec3 {
    p.clamp(center - half, center + half)
}

fn capsule_closest_point(center: Vec3, half_height: f32, target: Vec3) -> Vec3 {
    let y = target.y.clamp(center.y - half_height, center.y + half_height);
    Vec3::new(center.x, y, center.z)
}

fn detect_contact(a: &RigidBody, b: &RigidBody) -> Option<Contact> {
    let pa = Vec3::from_array(a.position);
    let pb = Vec3::from_array(b.position);
    match (a.collider, b.collider) {
        (Collider::Sphere { radius: ra }, Collider::Sphere { radius: rb }) => {
            sphere_vs_sphere(pa, ra, pb, rb)
        }
        (Collider::Sphere { radius }, Collider::Plane { normal, offset }) => {
            let n = Vec3::from_array(normal).try_normalize()?;
            let dist = pa.dot(n) - offset;
            if dist < radius {
                Some(Contact {
                    normal: -n, // from sphere A toward plane B
                    penetration: radius - dist,
                })
            } else {
                None
            }
        }
        (Collider::Plane { normal, offset }, Collider::Sphere { radius }) => {
            let n = Vec3::from_array(normal).try_normalize()?;
            let dist = pb.dot(n) - offset;
            if dist < radius {
                Some(Contact {
                    normal: n, // from plane A toward sphere B
                    penetration: radius - dist,
                })
            } else {
                None
            }
        }
        (Collider::Box { half_extents }, Collider::Plane { normal, offset }) => {
            let n = Vec3::from_array(normal).try_normalize()?;
            let h = Vec3::from_array(half_extents).abs();
            let proj_r = h.x * n.x.abs() + h.y * n.y.abs() + h.z * n.z.abs();
            let dist = pa.dot(n) - offset;
            if dist < proj_r {
                Some(Contact {
                    normal: -n,
                    penetration: proj_r - dist,
                })
            } else {
                None
            }
        }
        (Collider::Plane { normal, offset }, Collider::Box { half_extents }) => {
            let n = Vec3::from_array(normal).try_normalize()?;
            let h = Vec3::from_array(half_extents).abs();
            let proj_r = h.x * n.x.abs() + h.y * n.y.abs() + h.z * n.z.abs();
            let dist = pb.dot(n) - offset;
            if dist < proj_r {
                Some(Contact {
                    normal: n,
                    penetration: proj_r - dist,
                })
            } else {
                None
            }
        }
        (Collider::Capsule { radius, half_height }, Collider::Plane { normal, offset }) => {
            let n = Vec3::from_array(normal).try_normalize()?;
            let bottom = pa - Vec3::Y * half_height;
            let top = pa + Vec3::Y * half_height;
            let d = (bottom.dot(n) - offset).min(top.dot(n) - offset);
            if d < radius {
                Some(Contact {
                    normal: -n,
                    penetration: radius - d,
                })
            } else {
                None
            }
        }
        (Collider::Plane { normal, offset }, Collider::Capsule { radius, half_height }) => {
            let n = Vec3::from_array(normal).try_normalize()?;
            let bottom = pb - Vec3::Y * half_height;
            let top = pb + Vec3::Y * half_height;
            let d = (bottom.dot(n) - offset).min(top.dot(n) - offset);
            if d < radius {
                Some(Contact {
                    normal: n,
                    penetration: radius - d,
                })
            } else {
                None
            }
        }
        (Collider::Sphere { radius }, Collider::Box { half_extents }) => {
            sphere_vs_box(pa, radius, pb, Vec3::from_array(half_extents).abs())
        }
        (Collider::Box { half_extents }, Collider::Sphere { radius }) => {
            sphere_vs_box(pb, radius, pa, Vec3::from_array(half_extents).abs()).map(|c| Contact {
                normal: -c.normal,
                penetration: c.penetration,
            })
        }
        (Collider::Box { half_extents: ha }, Collider::Box { half_extents: hb }) => {
            let ha = Vec3::from_array(ha).abs();
            let hb = Vec3::from_array(hb).abs();
            let d = pb - pa;
            let ox = (ha.x + hb.x) - d.x.abs();
            let oy = (ha.y + hb.y) - d.y.abs();
            let oz = (ha.z + hb.z) - d.z.abs();
            if ox <= 0.0 || oy <= 0.0 || oz <= 0.0 {
                return None;
            }
            if ox <= oy && ox <= oz {
                Some(Contact {
                    normal: Vec3::new(if d.x >= 0.0 { 1.0 } else { -1.0 }, 0.0, 0.0),
                    penetration: ox,
                })
            } else if oy <= oz {
                Some(Contact {
                    normal: Vec3::new(0.0, if d.y >= 0.0 { 1.0 } else { -1.0 }, 0.0),
                    penetration: oy,
                })
            } else {
                Some(Contact {
                    normal: Vec3::new(0.0, 0.0, if d.z >= 0.0 { 1.0 } else { -1.0 }),
                    penetration: oz,
                })
            }
        }
        (Collider::Capsule { radius: ra, half_height: ha }, Collider::Sphere { radius: rb }) => {
            let cp = capsule_closest_point(pa, ha, pb);
            sphere_vs_sphere(cp, ra, pb, rb)
        }
        (Collider::Sphere { radius: ra }, Collider::Capsule { radius: rb, half_height: hb }) => {
            let cp = capsule_closest_point(pb, hb, pa);
            sphere_vs_sphere(pa, ra, cp, rb)
        }
        (
            Collider::Capsule { radius: ra, half_height: ha },
            Collider::Capsule { radius: rb, half_height: hb },
        ) => {
            let cpa = capsule_closest_point(pa, ha, pb);
            let cpb = capsule_closest_point(pb, hb, cpa);
            sphere_vs_sphere(cpa, ra, cpb, rb)
        }
        (Collider::Capsule { radius, half_height }, Collider::Box { half_extents }) => {
            let cp = capsule_closest_point(pa, half_height, pb);
            sphere_vs_box(cp, radius, pb, Vec3::from_array(half_extents).abs())
        }
        (Collider::Box { half_extents }, Collider::Capsule { radius, half_height }) => {
            let cp = capsule_closest_point(pb, half_height, pa);
            sphere_vs_box(cp, radius, pa, Vec3::from_array(half_extents).abs()).map(|c| Contact {
                normal: -c.normal,
                penetration: c.penetration,
            })
        }
        (Collider::Plane { .. }, Collider::Plane { .. }) => None,
    }
}

fn sphere_vs_sphere(pa: Vec3, ra: f32, pb: Vec3, rb: f32) -> Option<Contact> {
    let d = pb - pa;
    let r_sum = ra + rb;
    let dist_sq = d.length_squared();
    if dist_sq >= r_sum * r_sum {
        return None;
    }
    let dist = dist_sq.sqrt();
    let normal = if dist > 1.0e-6 { d / dist } else { Vec3::Y };
    Some(Contact {
        normal,
        penetration: r_sum - dist,
    })
}

fn sphere_vs_box(sp: Vec3, r: f32, bp: Vec3, half: Vec3) -> Option<Contact> {
    let closest = closest_point_on_aabb(sp, bp, half);
    let delta = closest - sp; // points from sphere A toward box B
    let dist_sq = delta.length_squared();
    if dist_sq >= r * r {
        return None;
    }
    let dist = dist_sq.sqrt();
    let normal = if dist > 1.0e-6 {
        delta / dist
    } else {
        (bp - sp).try_normalize().unwrap_or(Vec3::Y)
    };
    Some(Contact {
        normal,
        penetration: r - dist,
    })
}

fn raycast_body(ro: Vec3, rd: Vec3, max_t: f32, body: &RigidBody) -> Option<(f32, Vec3)> {
    let p = Vec3::from_array(body.position);
    match body.collider {
        Collider::Sphere { radius } => {
            let oc = ro - p;
            let b = oc.dot(rd);
            let c = oc.length_squared() - radius * radius;
            let disc = b * b - c;
            if disc < 0.0 {
                return None;
            }
            let t = -b - disc.sqrt();
            let t = if t >= 0.0 { t } else { -b + disc.sqrt() };
            if t < 0.0 || t > max_t {
                return None;
            }
            let hit = ro + rd * t;
            Some((t, (hit - p).try_normalize().unwrap_or(Vec3::Y)))
        }
        Collider::Box { half_extents } => {
            let h = Vec3::from_array(half_extents).abs();
            let min = p - h;
            let max = p + h;
            let mut tmin = -f32::INFINITY;
            let mut tmax = max_t;
            let mut hit_n = Vec3::Y;
            for axis in 0..3 {
                let d = rd[axis];
                let o = ro[axis];
                if d.abs() < 1.0e-7 {
                    if o < min[axis] || o > max[axis] {
                        return None;
                    }
                } else {
                    let inv = 1.0 / d;
                    let mut t1 = (min[axis] - o) * inv;
                    let mut t2 = (max[axis] - o) * inv;
                    let mut n = Vec3::ZERO;
                    n[axis] = -1.0;
                    if t1 > t2 {
                        std::mem::swap(&mut t1, &mut t2);
                        n[axis] = 1.0;
                    }
                    if t1 > tmin {
                        tmin = t1;
                        hit_n = n;
                    }
                    tmax = tmax.min(t2);
                    if tmin > tmax {
                        return None;
                    }
                }
            }
            if tmax < 0.0 {
                None
            } else {
                let t = tmin.max(0.0);
                let n = if tmin < 0.0 { -rd } else { hit_n };
                Some((t, n))
            }
        }
        Collider::Capsule {
            radius,
            half_height,
        } => {
            let r = radius.max(0.0);
            let hh = half_height.max(0.0);
            let ro_local = ro - p;
            let mut best: Option<(f32, Vec3)> = None;
            let mut consider = |t: f32, normal: Vec3| {
                if t >= 0.0 && t <= max_t && best.is_none_or(|(bt, _)| t < bt) {
                    best = Some((t, normal));
                }
            };

            // 1. Finite vertical cylinder: x^2 + z^2 = r^2, y in [-hh, +hh]
            if hh > 0.0 {
                let a = rd.x * rd.x + rd.z * rd.z;
                if a > 1.0e-12 {
                    let b = ro_local.x * rd.x + ro_local.z * rd.z;
                    let c = ro_local.x * ro_local.x + ro_local.z * ro_local.z - r * r;
                    let disc = b * b - a * c;
                    if disc >= 0.0 {
                        let sqrt_d = disc.sqrt();
                        for t in [(-b - sqrt_d) / a, (-b + sqrt_d) / a] {
                            let hit_local = ro_local + rd * t;
                            if hit_local.y >= -hh && hit_local.y <= hh {
                                let n = Vec3::new(hit_local.x, 0.0, hit_local.z)
                                    .try_normalize()
                                    .unwrap_or(Vec3::Y);
                                consider(t, n);
                            }
                        }
                    }
                }
            }

            // 2. Bottom (-hh) and top (+hh) hemispherical end-caps
            for (cap_y, is_top) in [(-hh, false), (hh, true)] {
                let cap_center_local = Vec3::Y * cap_y;
                let oc = ro_local - cap_center_local;
                let b = oc.dot(rd);
                let c_term = oc.length_squared() - r * r;
                let disc = b * b - c_term;
                if disc >= 0.0 {
                    let sqrt_d = disc.sqrt();
                    for t in [-b - sqrt_d, -b + sqrt_d] {
                        let hit_local = ro_local + rd * t;
                        let on_cap = if hh <= 1.0e-6 {
                            true
                        } else if is_top {
                            hit_local.y >= hh - 1.0e-5
                        } else {
                            hit_local.y <= -hh + 1.0e-5
                        };
                        if on_cap {
                            let n = (hit_local - cap_center_local)
                                .try_normalize()
                                .unwrap_or(if is_top { Vec3::Y } else { Vec3::NEG_Y });
                            consider(t, n);
                        }
                    }
                }
            }

            best
        }
        Collider::Plane { normal, offset } => {
            let n = Vec3::from_array(normal).try_normalize()?;
            let denom = n.dot(rd);
            if denom.abs() < 1.0e-6 {
                return None;
            }
            let t = (offset - n.dot(ro)) / denom;
            if t < 0.0 || t > max_t {
                return None;
            }
            Some((t, if denom < 0.0 { n } else { -n }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falling_sphere_bounces_on_plane_and_settles() {
        let mut world = PhysicsWorld::default();
        world.add_body(RigidBody::static_body(
            0,
            [0.0, 0.0, 0.0],
            Collider::Plane {
                normal: [0.0, 1.0, 0.0],
                offset: 0.0,
            },
        ));
        let mut ball = RigidBody::dynamic(1, [0.0, 3.0, 0.0], 1.0, Collider::Sphere { radius: 0.5 });
        ball.restitution = 0.6;
        world.add_body(ball);

        let mut bounced_up = false;
        for _ in 0..180 {
            world.step(1.0 / 60.0);
            let b = world.body(1).unwrap();
            assert!(b.position[1] >= 0.45, "sphere penetrated floor: {}", b.position[1]);
            if b.velocity[1] > 0.5 {
                bounced_up = true;
            }
        }
        assert!(bounced_up, "expected sphere to bounce upward off the floor");
    }

    #[test]
    fn box_sphere_impulse_and_exact_raycast() {
        let mut world = PhysicsWorld::new([0.0; 3]);
        let mut a = RigidBody::dynamic(1, [-2.0, 0.0, 0.0], 1.0, Collider::Sphere { radius: 0.5 });
        a.velocity = [4.0, 0.0, 0.0];
        a.restitution = 0.9;
        let b = RigidBody::dynamic(
            2,
            [0.0, 0.0, 0.0],
            1.0,
            Collider::Box {
                half_extents: [0.5, 0.5, 0.5],
            },
        );
        world.add_body(a);
        world.add_body(b);
        for _ in 0..40 {
            world.step(1.0 / 60.0);
        }
        assert!(
            world.body(2).unwrap().velocity[0] > 1.5,
            "box should gain +X momentum after sphere impact"
        );

        let hit = world
            .raycast([-10.0, 0.0, 0.0], [1.0, 0.0, 0.0], 30.0)
            .expect("expected raycast hit");
        assert!(hit.body_id == 1 || hit.body_id == 2);
        assert!(world.raycast([-10.0, 5.0, 0.0], [1.0, 0.0, 0.0], 30.0).is_none());
    }

    #[test]
    fn trigger_enter_and_exit_events_and_overlap_sphere() {
        let mut world = PhysicsWorld::new([0.0; 3]);
        let mut trig = RigidBody::static_body(10, [0.0, 0.0, 0.0], Collider::Sphere { radius: 1.0 });
        trig.is_trigger = true;
        world.add_body(trig);
        let mut mover = RigidBody::kinematic(20, [-2.0, 0.0, 0.0], Collider::Sphere { radius: 0.5 });
        mover.velocity = [3.0, 0.0, 0.0];
        world.add_body(mover);

        let mut entered = false;
        let mut exited = false;
        for _ in 0..120 {
            world.step(1.0 / 60.0);
            for ev in world.trigger_events() {
                if ev.trigger_id == 10 && ev.other_id == 20 {
                    match ev.kind {
                        TriggerKind::Enter => entered = true,
                        TriggerKind::Exit => exited = true,
                    }
                }
            }
        }
        assert!(entered && exited, "expected both trigger enter and exit");
        let ov = world.overlap_sphere([0.0, 0.0, 0.0], 1.2);
        assert!(ov.contains(&10));
    }

    #[test]
    fn thousand_body_physics_step_is_fast_and_finite() {
        let mut world = PhysicsWorld::default();
        world.add_body(RigidBody::static_body(
            0,
            [0.0; 3],
            Collider::Plane {
                normal: [0.0, 1.0, 0.0],
                offset: 0.0,
            },
        ));
        for i in 1..=1000u32 {
            let x = (i % 32) as f32 * 1.2 - 19.0;
            let z = (i / 32) as f32 * 1.2 - 19.0;
            let y = 1.0 + (i % 5) as f32 * 0.8;
            world.add_body(RigidBody::dynamic(
                i,
                [x, y, z],
                1.0,
                Collider::Sphere { radius: 0.35 },
            ));
        }
        world.step(1.0 / 60.0);
        assert_eq!(world.bodies().len(), 1001);
        assert!(world
            .bodies()
            .iter()
            .all(|b| b.position.iter().all(|v| v.is_finite())));
    }

    #[test]
    fn bvh_rayon_parallel_step_is_bitwise_deterministic_with_sequential() {
        let build_world = |threshold: usize| {
            let mut w = PhysicsWorld {
                parallel_threshold: threshold,
                ..Default::default()
            };
            w.add_body(RigidBody::static_body(
                0,
                [0.0; 3],
                Collider::Plane {
                    normal: [0.0, 1.0, 0.0],
                    offset: 0.0,
                },
            ));
            for i in 1..=1050u32 {
                let x = (i % 25) as f32 * 0.55 - 6.5;
                let z = ((i / 25) % 25) as f32 * 0.55 - 6.5;
                let y = 0.4 + (i % 7) as f32 * 0.52;
                let mut b = RigidBody::dynamic(i, [x, y, z], 1.0, Collider::Sphere { radius: 0.35 });
                b.velocity = [((i % 3) as f32 - 1.0) * 1.5, -0.5, ((i % 5) as f32 - 2.0) * 0.5];
                w.add_body(b);
            }
            w
        };

        let mut seq = build_world(usize::MAX);
        let mut par = build_world(1);
        for _ in 0..8 {
            seq.step(1.0 / 60.0);
            par.step(1.0 / 60.0);
        }
        assert_eq!(seq.last_contacts(), par.last_contacts());
        assert!(seq.last_contacts() > 0);
        for (a, b) in seq.bodies().iter().zip(par.bodies().iter()) {
            assert_eq!(a.position, b.position, "mismatch for body {}", a.id);
            assert_eq!(a.velocity, b.velocity, "vel mismatch for body {}", a.id);
        }
    }

    #[test]
    fn physics_world_collides_and_raycasts_trimesh_and_convex_hull() {
        let mut world = PhysicsWorld::default();
        let floor_tris = vec![
            [Vec3::new(-5.0, 0.0, -5.0), Vec3::new(5.0, 0.0, 5.0), Vec3::new(-5.0, 0.0, 5.0)],
            [Vec3::new(-5.0, 0.0, -5.0), Vec3::new(5.0, 0.0, -5.0), Vec3::new(5.0, 0.0, 5.0)],
        ];
        world.add_trimesh(100, TriMeshCollider::new(floor_tris));
        world.add_convex_hull(
            200,
            [3.0, 1.0, 0.0],
            ConvexHullCollider::from_box(Vec3::ZERO, Vec3::splat(0.75)),
        );

        let mut sphere = RigidBody::dynamic(1, [0.0, 1.5, 0.0], 1.0, Collider::Sphere { radius: 0.5 });
        sphere.restitution = 0.5;
        world.add_body(sphere);
        for _ in 0..90 {
            world.step(1.0 / 60.0);
        }
        let s = world.body(1).unwrap();
        assert!(s.position[1] >= 0.45 && s.position[1] < 1.2, "sphere y={}", s.position[1]);

        let tm_hit = world.raycast([0.0, 4.0, 2.0], [0.0, -1.0, 0.0], 10.0).unwrap();
        assert_eq!(tm_hit.body_id, 100);
        assert!((tm_hit.distance - 4.0).abs() < 1e-3);

        let hull_hit = world.raycast([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], 10.0).unwrap();
        assert_eq!(hull_hit.body_id, 200);
        assert!((hull_hit.distance - 2.25).abs() < 0.05);

        let ov = world.overlap_sphere([3.0, 1.0, 0.0], 0.5);
        assert!(ov.contains(&200));
    }

    #[test]
    fn capsule_raycast_hits_mid_shaft_and_end_caps_exactly() {
        let mut world = PhysicsWorld::default();
        world.add_body(RigidBody::static_body(
            1,
            [0.0, 0.0, 0.0],
            Collider::Capsule {
                radius: 0.3,
                half_height: 2.0,
            },
        ));
        world.add_body(RigidBody::static_body(
            2,
            [10.0, 0.0, 0.0],
            Collider::Capsule {
                radius: 0.35,
                half_height: 0.9,
            },
        ));

        // Mid-shaft hit on tall capsule (hh=2.0, r=0.3) at y=1.0
        let tall_hit = world
            .raycast([-5.0, 1.0, 0.0], [1.0, 0.0, 0.0], 10.0)
            .expect("mid-shaft of tall capsule must be hit");
        assert_eq!(tall_hit.body_id, 1);
        assert!((tall_hit.distance - 4.7).abs() < 1e-4, "dist={}", tall_hit.distance);
        assert!((tall_hit.normal[0] - (-1.0)).abs() < 1e-4);
        assert!(tall_hit.normal[1].abs() < 1e-4);

        // Mid-shaft hit on humanoid capsule (hh=0.9, r=0.35) at y=0.45
        let std_hit = world
            .raycast([5.0, 0.45, 0.0], [1.0, 0.0, 0.0], 10.0)
            .expect("mid-shaft of humanoid capsule must be hit");
        assert_eq!(std_hit.body_id, 2);
        assert!((std_hit.distance - 4.65).abs() < 1e-4, "dist={}", std_hit.distance);
        assert!((std_hit.normal[0] - (-1.0)).abs() < 1e-4);

        // Axial top-cap hit straight down onto humanoid capsule (top = 0.9 + 0.35 = 1.25)
        let top_hit = world
            .raycast([10.0, 4.0, 0.0], [0.0, -1.0, 0.0], 10.0)
            .expect("top cap must be hit axially");
        assert_eq!(top_hit.body_id, 2);
        assert!((top_hit.distance - 2.75).abs() < 1e-4, "dist={}", top_hit.distance);
        assert!((top_hit.normal[1] - 1.0).abs() < 1e-4);

        // Diagonal bottom-cap hit on tall capsule (bottom center y=-2.0)
        let bot_hit = world
            .raycast([0.0, -5.0, 0.0], [0.0, 1.0, 0.0], 10.0)
            .expect("bottom cap must be hit");
        assert_eq!(bot_hit.body_id, 1);
        assert!((bot_hit.distance - 2.7).abs() < 1e-4, "dist={}", bot_hit.distance);
        assert!((bot_hit.normal[1] - (-1.0)).abs() < 1e-4);

        // Miss above top cap
        assert!(world.raycast([5.0, 1.30, 0.0], [1.0, 0.0, 0.0], 10.0).is_none());
    }
}
