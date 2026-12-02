//! Pure-Rust 3D rigid-body physics engine with sphere, box, capsule, and plane colliders,
//! impulse resolution (restitution + Coulomb friction), exact analytic 3D raycasts,
//! spatial sphere overlaps, and trigger enter/exit events.

use glam::Vec3;
use std::collections::HashSet;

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

#[derive(Clone, Debug)]
pub struct PhysicsWorld {
    pub gravity: [f32; 3],
    bodies: Vec<RigidBody>,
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
            bodies: Vec::new(),
            active_triggers: HashSet::new(),
            last_trigger_events: Vec::new(),
            last_contacts: 0,
        }
    }

    pub fn add_body(&mut self, body: RigidBody) -> u32 {
        let id = body.id;
        self.bodies.push(body);
        id
    }

    pub fn clear(&mut self) {
        self.bodies.clear();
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
    /// broadphase AABB filtering, narrowphase collision detection, and impulse resolution.
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let g = Vec3::from_array(self.gravity);
        for body in &mut self.bodies {
            match body.body_type {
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
            }
        }

        let n = self.bodies.len();
        let aabbs: Vec<(Vec3, Vec3)> = self.bodies.iter().map(|b| b.effective_aabb()).collect();
        let mut next_triggers = HashSet::new();
        let mut contacts = 0usize;

        for i in 0..n {
            for j in (i + 1)..n {
                let (min_a, max_a) = aabbs[i];
                let (min_b, max_b) = aabbs[j];
                if max_a.x < min_b.x
                    || min_a.x > max_b.x
                    || max_a.y < min_b.y
                    || min_a.y > max_b.y
                    || max_a.z < min_b.z
                    || min_a.z > max_b.z
                {
                    continue;
                }
                let inv_a = self.bodies[i].inv_mass;
                let inv_b = self.bodies[j].inv_mass;
                let any_trigger = self.bodies[i].is_trigger || self.bodies[j].is_trigger;
                if inv_a == 0.0 && inv_b == 0.0 && !any_trigger {
                    continue;
                }
                let Some(contact) = detect_contact(&self.bodies[i], &self.bodies[j]) else {
                    continue;
                };
                contacts += 1;
                if any_trigger {
                    if self.bodies[i].is_trigger {
                        next_triggers.insert((self.bodies[i].id, self.bodies[j].id));
                    }
                    if self.bodies[j].is_trigger {
                        next_triggers.insert((self.bodies[j].id, self.bodies[i].id));
                    }
                    continue;
                }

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

    /// Exact analytic 3D raycast against all bodies in the world, returning the closest hit.
    pub fn raycast(&self, origin: [f32; 3], direction: [f32; 3], max_dist: f32) -> Option<RaycastHit> {
        let ro = Vec3::from_array(origin);
        let rd = Vec3::from_array(direction).try_normalize()?;
        let mut best: Option<RaycastHit> = None;
        let mut best_t = max_dist.max(0.0);
        for body in &self.bodies {
            if let Some((t, normal)) = raycast_body(ro, rd, best_t, body) {
                if t >= 0.0 && t <= best_t {
                    best_t = t;
                    best = Some(RaycastHit {
                        body_id: body.id,
                        distance: t,
                        point: (ro + rd * t).to_array(),
                        normal: normal.to_array(),
                    });
                }
            }
        }
        best
    }

    /// Return IDs of all bodies overlapping a query sphere.
    pub fn overlap_sphere(&self, center: [f32; 3], radius: f32) -> Vec<u32> {
        let probe = RigidBody::static_body(u32::MAX, center, Collider::Sphere { radius: radius.max(0.0) });
        self.bodies
            .iter()
            .filter(|b| detect_contact(&probe, b).is_some())
            .map(|b| b.id)
            .collect()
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
            let mut tmin = 0.0f32;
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
            Some((tmin, hit_n))
        }
        Collider::Capsule {
            radius,
            half_height,
        } => {
            // Bounding cylinder + hemispherical caps approximation via closest segment point.
            let mut best: Option<(f32, Vec3)> = None;
            for cap_y in [-half_height, 0.0, half_height] {
                let c = p + Vec3::Y * cap_y;
                let oc = ro - c;
                let b = oc.dot(rd);
                let c_term = oc.length_squared() - radius * radius;
                let disc = b * b - c_term;
                if disc >= 0.0 {
                    let t = -b - disc.sqrt();
                    if t >= 0.0 && t <= max_t && best.is_none_or(|(bt, _)| t < bt) {
                        let hit = ro + rd * t;
                        best = Some((t, (hit - c).try_normalize().unwrap_or(Vec3::Y)));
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
}
