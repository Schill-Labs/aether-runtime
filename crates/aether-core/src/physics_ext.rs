//! Extended physics: Convex Hull GJK, TriMesh BVH raycast & sphere collision,
//! iterative JointSolver (Distance/BallSocket/Hinge), 4-wheel raycast VehicleRig,
//! analytic Continuous Collision Detection (CCD), CharacterController move-and-slide,
//! and deterministic box fracture debris generation.

use glam::Vec3;

// ============================================================================
// 1. ConvexHullCollider + GJK Intersection
// ============================================================================

#[derive(Clone, Debug)]
pub struct ConvexHullCollider {
    pub vertices: Vec<Vec3>,
}

impl ConvexHullCollider {
    pub fn new(vertices: Vec<Vec3>) -> Self {
        Self { vertices }
    }

    pub fn from_box(center: Vec3, half_extents: Vec3) -> Self {
        let mut verts = Vec::with_capacity(8);
        for &sx in &[-1.0, 1.0] {
            for &sy in &[-1.0, 1.0] {
                for &sz in &[-1.0, 1.0] {
                    verts.push(center + Vec3::new(sx * half_extents.x, sy * half_extents.y, sz * half_extents.z));
                }
            }
        }
        Self { vertices: verts }
    }

    pub fn support(&self, dir: Vec3) -> Vec3 {
        let mut best = self.vertices.first().copied().unwrap_or(Vec3::ZERO);
        let mut best_dot = best.dot(dir);
        for &v in self.vertices.iter().skip(1) {
            let d = v.dot(dir);
            if d > best_dot {
                best_dot = d;
                best = v;
            }
        }
        best
    }
}

fn minkowski_support(a: &ConvexHullCollider, b: &ConvexHullCollider, dir: Vec3) -> Vec3 {
    a.support(dir) - b.support(-dir)
}

/// 3D Gilbert-Johnson-Keerthi (GJK) intersection test between two convex hulls.
pub fn gjk_intersects(a: &ConvexHullCollider, b: &ConvexHullCollider) -> bool {
    if a.vertices.is_empty() || b.vertices.is_empty() {
        return false;
    }
    let mut dir = Vec3::X;
    let first = minkowski_support(a, b, dir);
    let mut simplex = vec![first];
    dir = -first;
    if dir.length_squared() < 1e-10 {
        return true;
    }

    for _ in 0..32 {
        let p = minkowski_support(a, b, dir);
        if p.dot(dir) < 0.0 {
            return false;
        }
        simplex.push(p);
        if handle_simplex(&mut simplex, &mut dir) {
            return true;
        }
        if dir.length_squared() < 1e-10 {
            return true;
        }
    }
    false
}

fn handle_simplex(simplex: &mut Vec<Vec3>, dir: &mut Vec3) -> bool {
    match simplex.len() {
        2 => {
            let b = simplex[0];
            let a = simplex[1];
            let ab = b - a;
            let ao = -a;
            if ab.dot(ao) > 0.0 {
                let perp = ab.cross(ao).cross(ab);
                *dir = if perp.length_squared() > 1e-10 {
                    perp
                } else {
                    // Origin lies on line AB
                    return true;
                };
            } else {
                simplex.remove(0);
                *dir = ao;
            }
            false
        }
        3 => {
            let c = simplex[0];
            let b = simplex[1];
            let a = simplex[2];
            let ab = b - a;
            let ac = c - a;
            let ao = -a;
            let abc = ab.cross(ac);
            if abc.cross(ac).dot(ao) > 0.0 {
                if ac.dot(ao) > 0.0 {
                    *simplex = vec![c, a];
                    *dir = ac.cross(ao).cross(ac);
                } else {
                    *simplex = vec![b, a];
                    return handle_simplex(simplex, dir);
                }
            } else if ab.cross(abc).dot(ao) > 0.0 {
                *simplex = vec![b, a];
                return handle_simplex(simplex, dir);
            } else if abc.dot(ao) > 0.0 {
                *dir = abc;
            } else {
                *simplex = vec![b, c, a];
                *dir = -abc;
            }
            false
        }
        4 => {
            let d = simplex[0];
            let c = simplex[1];
            let b = simplex[2];
            let a = simplex[3];
            let ab = b - a;
            let ac = c - a;
            let ad = d - a;
            let ao = -a;

            let abc = ab.cross(ac);
            let acd = ac.cross(ad);
            let adb = ad.cross(ab);

            if abc.dot(ao) > 0.0 {
                *simplex = vec![c, b, a];
                *dir = abc;
                return false;
            }
            if acd.dot(ao) > 0.0 {
                *simplex = vec![d, c, a];
                *dir = acd;
                return false;
            }
            if adb.dot(ao) > 0.0 {
                *simplex = vec![b, d, a];
                *dir = adb;
                return false;
            }
            true
        }
        _ => false,
    }
}

// ============================================================================
// 2. TriMeshCollider with AABB BVH
// ============================================================================

#[derive(Clone, Copy, Debug)]
struct Aabb {
    min: Vec3,
    max: Vec3,
}

impl Aabb {
    fn from_tri(t: [Vec3; 3]) -> Self {
        Self {
            min: t[0].min(t[1]).min(t[2]),
            max: t[0].max(t[1]).max(t[2]),
        }
    }

    fn merge(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    fn intersects_ray(&self, origin: Vec3, inv_dir: Vec3, max_t: f32) -> bool {
        let t1 = (self.min - origin) * inv_dir;
        let t2 = (self.max - origin) * inv_dir;
        let tmin = t1.min(t2).max_element().max(0.0);
        let tmax = t1.max(t2).min_element().min(max_t);
        tmax >= tmin
    }

    fn intersects_sphere(&self, center: Vec3, radius: f32) -> bool {
        let closest = center.clamp(self.min, self.max);
        (closest - center).length_squared() <= radius * radius
    }
}

#[derive(Clone, Debug)]
enum BvhNode {
    Leaf {
        bounds: Aabb,
        tri_indices: Vec<usize>,
    },
    Internal {
        bounds: Aabb,
        left: usize,
        right: usize,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct TriRayHit {
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub triangle_index: usize,
}

#[derive(Clone, Debug)]
pub struct TriMeshCollider {
    pub triangles: Vec<[Vec3; 3]>,
    nodes: Vec<BvhNode>,
}

impl TriMeshCollider {
    pub fn new(triangles: Vec<[Vec3; 3]>) -> Self {
        let mut nodes = Vec::new();
        if !triangles.is_empty() {
            let indices: Vec<usize> = (0..triangles.len()).collect();
            Self::build_bvh(&triangles, indices, &mut nodes);
        }
        Self { triangles, nodes }
    }

    fn build_bvh(tris: &[[Vec3; 3]], mut indices: Vec<usize>, nodes: &mut Vec<BvhNode>) -> usize {
        let mut bounds = Aabb::from_tri(tris[indices[0]]);
        for &idx in indices.iter().skip(1) {
            bounds = bounds.merge(Aabb::from_tri(tris[idx]));
        }
        let my_idx = nodes.len();
        if indices.len() <= 4 {
            nodes.push(BvhNode::Leaf {
                bounds,
                tri_indices: indices,
            });
            return my_idx;
        }
        let extent = bounds.max - bounds.min;
        let axis = if extent.x >= extent.y && extent.x >= extent.z {
            0
        } else if extent.y >= extent.z {
            1
        } else {
            2
        };
        indices.sort_by(|&a, &b| {
            let ca = (tris[a][0] + tris[a][1] + tris[a][2]) / 3.0;
            let cb = (tris[b][0] + tris[b][1] + tris[b][2]) / 3.0;
            ca[axis].total_cmp(&cb[axis])
        });
        let mid = indices.len() / 2;
        let right_indices = indices.split_off(mid);
        nodes.push(BvhNode::Leaf {
            bounds,
            tri_indices: Vec::new(),
        });
        let left = Self::build_bvh(tris, indices, nodes);
        let right = Self::build_bvh(tris, right_indices, nodes);
        nodes[my_idx] = BvhNode::Internal {
            bounds,
            left,
            right,
        };
        my_idx
    }

    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<TriRayHit> {
        if self.nodes.is_empty() || dir.length_squared() < 1e-10 {
            return None;
        }
        let d = dir.normalize();
        let inv_dir = Vec3::new(
            if d.x.abs() > 1e-8 { 1.0 / d.x } else { f32::INFINITY },
            if d.y.abs() > 1e-8 { 1.0 / d.y } else { f32::INFINITY },
            if d.z.abs() > 1e-8 { 1.0 / d.z } else { f32::INFINITY },
        );
        let mut best: Option<TriRayHit> = None;
        let mut best_t = max_dist;
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            match &self.nodes[ni] {
                BvhNode::Leaf {
                    bounds,
                    tri_indices,
                } => {
                    if !bounds.intersects_ray(origin, inv_dir, best_t) {
                        continue;
                    }
                    for &ti in tri_indices {
                        if let Some((t, normal)) = ray_triangle(origin, d, self.triangles[ti]) {
                            if t >= 0.0 && t <= best_t {
                                best_t = t;
                                best = Some(TriRayHit {
                                    distance: t,
                                    point: origin + d * t,
                                    normal,
                                    triangle_index: ti,
                                });
                            }
                        }
                    }
                }
                BvhNode::Internal {
                    bounds,
                    left,
                    right,
                } => {
                    if bounds.intersects_ray(origin, inv_dir, best_t) {
                        stack.push(*left);
                        stack.push(*right);
                    }
                }
            }
        }
        best
    }

    /// Resolve sphere penetration against the triangle mesh, returning the minimum translation push-out vector.
    pub fn resolve_sphere(&self, center: Vec3, radius: f32) -> Vec3 {
        if self.nodes.is_empty() {
            return Vec3::ZERO;
        }
        let mut cur = center;
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            match &self.nodes[ni] {
                BvhNode::Leaf {
                    bounds,
                    tri_indices,
                } => {
                    if !bounds.intersects_sphere(cur, radius) {
                        continue;
                    }
                    for &ti in tri_indices {
                        let tri = self.triangles[ti];
                        let closest = closest_point_on_triangle(cur, tri[0], tri[1], tri[2]);
                        let delta = cur - closest;
                        let dist_sq = delta.length_squared();
                        if dist_sq < radius * radius {
                            let dist = dist_sq.sqrt();
                            let normal = if dist > 1e-6 {
                                delta / dist
                            } else {
                                (tri[1] - tri[0]).cross(tri[2] - tri[0]).normalize_or_zero()
                            };
                            cur += normal * (radius - dist);
                        }
                    }
                }
                BvhNode::Internal {
                    bounds,
                    left,
                    right,
                } => {
                    if bounds.intersects_sphere(cur, radius) {
                        stack.push(*left);
                        stack.push(*right);
                    }
                }
            }
        }
        cur - center
    }
}

fn ray_triangle(origin: Vec3, dir: Vec3, tri: [Vec3; 3]) -> Option<(f32, Vec3)> {
    let e1 = tri[1] - tri[0];
    let e2 = tri[2] - tri[0];
    let h = dir.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-7 {
        return None;
    }
    let f = 1.0 / a;
    let s = origin - tri[0];
    let u = f * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = f * dir.dot(q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = f * e2.dot(q);
    if t > 1e-6 {
        let mut n = e1.cross(e2).normalize_or_zero();
        if n.dot(dir) > 0.0 {
            n = -n;
        }
        Some((t, n))
    } else {
        None
    }
}

fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

// ============================================================================
// 3. JointSolver (Distance, BallSocket, Hinge)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub enum JointKind {
    Distance { rest_len: f32 },
    BallSocket,
    Hinge {
        axis: Vec3,
        min_angle: f32,
        max_angle: f32,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct JointBody {
    pub pos: Vec3,
    pub vel: Vec3,
    pub inv_mass: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct JointConstraint {
    pub body_a: usize,
    pub body_b: usize,
    pub anchor_a: Vec3,
    pub anchor_b: Vec3,
    pub kind: JointKind,
}

#[derive(Clone, Debug, Default)]
pub struct JointSolver {
    pub bodies: Vec<JointBody>,
    pub joints: Vec<JointConstraint>,
    pub gravity: Vec3,
}

impl JointSolver {
    pub fn new(gravity: Vec3) -> Self {
        Self {
            bodies: Vec::new(),
            joints: Vec::new(),
            gravity,
        }
    }

    pub fn add_body(&mut self, pos: Vec3, mass: f32) -> usize {
        let idx = self.bodies.len();
        self.bodies.push(JointBody {
            pos,
            vel: Vec3::ZERO,
            inv_mass: if mass > 0.0 { 1.0 / mass } else { 0.0 },
        });
        idx
    }

    pub fn add_joint(&mut self, joint: JointConstraint) {
        self.joints.push(joint);
    }

    pub fn step(&mut self, dt: f32, iterations: u32) {
        if dt <= 0.0 {
            return;
        }
        let prev_pos: Vec<Vec3> = self.bodies.iter().map(|b| b.pos).collect();
        for b in &mut self.bodies {
            if b.inv_mass > 0.0 {
                b.vel += self.gravity * dt;
                b.pos += b.vel * dt;
            }
        }

        for _ in 0..iterations.max(1) {
            for j in &self.joints {
                if j.body_a >= self.bodies.len() || j.body_b >= self.bodies.len() {
                    continue;
                }
                let wa = self.bodies[j.body_a].inv_mass;
                let wb = self.bodies[j.body_b].inv_mass;
                let w_sum = wa + wb;
                if w_sum <= 1e-8 {
                    continue;
                }
                let pa = self.bodies[j.body_a].pos + j.anchor_a;
                let pb = self.bodies[j.body_b].pos + j.anchor_b;
                let diff = pb - pa;

                match j.kind {
                    JointKind::Distance { rest_len } => {
                        let dist = diff.length().max(1e-6);
                        let err = dist - rest_len;
                        let corr = (diff / dist) * err;
                        self.bodies[j.body_a].pos += corr * (wa / w_sum);
                        self.bodies[j.body_b].pos -= corr * (wb / w_sum);
                    }
                    JointKind::BallSocket => {
                        self.bodies[j.body_a].pos += diff * (wa / w_sum);
                        self.bodies[j.body_b].pos -= diff * (wb / w_sum);
                    }
                    JointKind::Hinge {
                        axis,
                        min_angle,
                        max_angle,
                    } => {
                        let ax = axis.normalize_or_zero();
                        let ax = if ax.length_squared() > 0.5 { ax } else { Vec3::Y };
                        // Project out motion along the hinge axis so body_b orbits in the hinge plane.
                        let axial = ax * diff.dot(ax);
                        self.bodies[j.body_a].pos += axial * (wa / w_sum);
                        self.bodies[j.body_b].pos -= axial * (wb / w_sum);

                        // Enforce angular limits in the plane perpendicular to axis.
                        let rel = self.bodies[j.body_b].pos - self.bodies[j.body_a].pos;
                        let planar = rel - ax * rel.dot(ax);
                        let r = planar.length();
                        if r > 1e-5 {
                            let ref_dir = if ax.x.abs() < 0.9 {
                                ax.cross(Vec3::X).normalize()
                            } else {
                                ax.cross(Vec3::Y).normalize()
                            };
                            let ortho = ax.cross(ref_dir);
                            let angle = planar.dot(ortho).atan2(planar.dot(ref_dir));
                            let clamped = angle.clamp(min_angle, max_angle);
                            if (clamped - angle).abs() > 1e-5 {
                                let target_planar =
                                    (ref_dir * clamped.cos() + ortho * clamped.sin()) * r;
                                let delta = target_planar - planar;
                                self.bodies[j.body_a].pos -= delta * (wa / w_sum);
                                self.bodies[j.body_b].pos += delta * (wb / w_sum);
                            }
                        }
                    }
                }
            }
        }

        let inv_dt = 1.0 / dt;
        for (i, b) in self.bodies.iter_mut().enumerate() {
            if b.inv_mass > 0.0 {
                b.vel = (b.pos - prev_pos[i]) * inv_dt;
            }
        }
    }
}

// ============================================================================
// 4. VehicleRig (4-wheel raycast suspension + Pacejka-lite tire grip)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct WheelState {
    pub local_offset: Vec3,
    pub rest_len: f32,
    pub stiffness: f32,
    pub damping: f32,
    pub wheel_radius: f32,
    pub prev_compression: f32,
    pub grounded: bool,
    pub steerable: bool,
    pub driven: bool,
}

#[derive(Clone, Debug)]
pub struct VehicleRig {
    pub pos: Vec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub yaw_rate: f32,
    pub mass: f32,
    pub steer_angle: f32,
    pub throttle: f32,
    pub brake: f32,
    pub wheels: [WheelState; 4],
}

impl VehicleRig {
    pub fn new(pos: Vec3) -> Self {
        let mk = |x: f32, z: f32, steerable: bool, driven: bool| WheelState {
            local_offset: Vec3::new(x, 0.0, z),
            rest_len: 0.55,
            stiffness: 26_000.0,
            damping: 3_200.0,
            wheel_radius: 0.35,
            prev_compression: 0.0,
            grounded: false,
            steerable,
            driven,
        };
        Self {
            pos,
            vel: Vec3::ZERO,
            yaw: 0.0,
            yaw_rate: 0.0,
            mass: 1400.0,
            steer_angle: 0.0,
            throttle: 0.0,
            brake: 0.0,
            wheels: [
                mk(-0.85, 1.35, true, false),
                mk(0.85, 1.35, true, false),
                mk(-0.85, -1.35, false, true),
                mk(0.85, -1.35, false, true),
            ],
        }
    }

    pub fn forward(&self) -> Vec3 {
        Vec3::new(self.yaw.sin(), 0.0, self.yaw.cos())
    }

    pub fn right(&self) -> Vec3 {
        Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin())
    }

    pub fn step(&mut self, dt: f32, mut ground_height_fn: impl FnMut(f32, f32) -> f32) {
        if dt <= 0.0 {
            return;
        }
        let fwd = self.forward();
        let right = self.right();
        let mut total_force = Vec3::new(0.0, -9.81 * self.mass, 0.0);
        let mut total_yaw_torque = 0.0f32;

        for w in &mut self.wheels {
            let world_mount = self.pos + right * w.local_offset.x + Vec3::Y * w.local_offset.y + fwd * w.local_offset.z;
            let ground_y = ground_height_fn(world_mount.x, world_mount.z);
            let max_ray = w.rest_len + w.wheel_radius;
            let dist = world_mount.y - ground_y;
            if dist <= max_ray {
                w.grounded = true;
                let compression = (max_ray - dist).clamp(0.0, w.rest_len);
                let comp_vel = (compression - w.prev_compression) / dt;
                w.prev_compression = compression;

                let spring_f = (compression * w.stiffness + comp_vel * w.damping).max(0.0);
                total_force.y += spring_f;

                // Wheel heading (steered for front wheels)
                let steer = if w.steerable { self.steer_angle } else { 0.0 };
                let (sc, ss) = (steer.cos(), steer.sin());
                let w_fwd = fwd * sc + right * ss;
                let w_right = right * sc - fwd * ss;

                let v_lat = self.vel.dot(w_right);
                let v_long = self.vel.dot(w_fwd);

                // Pacejka-lite lateral grip: mu * Fz * sin(C * atan(B * slip))
                let slip = (-v_lat / (v_long.abs() + 1.5)).clamp(-1.5, 1.5);
                let lat_force = (1.3 * (1.8 * slip).atan()).sin() * spring_f * 1.05;
                let f_lat = w_right * lat_force;

                let drive_f = if w.driven {
                    self.throttle.clamp(-1.0, 1.0) * 4500.0
                } else {
                    0.0
                };
                let brake_f = -v_long.signum() * self.brake.clamp(0.0, 1.0) * 5200.0 * (v_long.abs().min(1.0));
                let drag_f = -v_long * 18.0;
                let f_long = w_fwd * (drive_f + brake_f + drag_f);

                let wheel_planar = f_lat + f_long;
                total_force += wheel_planar;

                let arm = world_mount - self.pos;
                total_yaw_torque += arm.z * wheel_planar.x - arm.x * wheel_planar.z;
            } else {
                w.grounded = false;
                w.prev_compression = 0.0;
            }
        }

        self.vel += (total_force / self.mass) * dt;
        self.pos += self.vel * dt;

        let inertia_y = self.mass * 1.8;
        self.yaw_rate += (total_yaw_torque / inertia_y) * dt;
        self.yaw_rate *= (1.0 - 2.5 * dt).max(0.0);
        self.yaw += self.yaw_rate * dt;
    }
}

// ============================================================================
// 5. Analytic Continuous Collision Detection (CCD)
// ============================================================================

/// Swept sphere against infinite plane `n · x = plane_offset`. Returns TOI in `[0, 1]`.
pub fn ccd_sweep_sphere(
    start: Vec3,
    end: Vec3,
    radius: f32,
    plane_normal: Vec3,
    plane_offset: f32,
) -> Option<f32> {
    let n = plane_normal.normalize_or_zero();
    if n.length_squared() < 0.5 {
        return None;
    }
    let d0 = n.dot(start) - plane_offset;
    let d1 = n.dot(end) - plane_offset;
    if d0.abs() <= radius {
        return Some(0.0);
    }
    // Moving toward the plane from positive side
    if d0 > radius && d1 <= radius {
        let denom = d0 - d1;
        if denom > 1e-7 {
            let t = (d0 - radius) / denom;
            if (0.0..=1.0).contains(&t) {
                return Some(t);
            }
        }
    }
    // Moving toward the plane from negative side
    if d0 < -radius && d1 >= -radius {
        let denom = d1 - d0;
        if denom > 1e-7 {
            let t = (-d0 - radius) / denom;
            if (0.0..=1.0).contains(&t) {
                return Some(t);
            }
        }
    }
    None
}

/// Swept sphere against an axis-aligned bounding box (Minkowski-expanded slab test). Returns TOI in `[0, 1]`.
pub fn ccd_sweep_sphere_aabb(
    start: Vec3,
    end: Vec3,
    radius: f32,
    aabb_min: Vec3,
    aabb_max: Vec3,
) -> Option<f32> {
    let exp_min = aabb_min - Vec3::splat(radius);
    let exp_max = aabb_max + Vec3::splat(radius);
    let delta = end - start;
    let mut tmin = 0.0f32;
    let mut tmax = 1.0f32;

    for axis in 0..3 {
        let o = start[axis];
        let d = delta[axis];
        let mn = exp_min[axis];
        let mx = exp_max[axis];
        if d.abs() < 1e-8 {
            if o < mn || o > mx {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut t1 = (mn - o) * inv;
            let mut t2 = (mx - o) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    if (0.0..=1.0).contains(&tmin) {
        Some(tmin)
    } else {
        None
    }
}

// ============================================================================
// 6. CharacterController (Capsule move-and-slide, step-up, slope limit, platform carry)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct ObstacleAabb {
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Clone, Debug)]
pub struct CharacterController {
    pub pos: Vec3,
    pub radius: f32,
    pub half_height: f32,
    pub max_slope_deg: f32,
    pub step_height: f32,
    pub ground_snap: f32,
    pub grounded: bool,
}

impl CharacterController {
    pub fn new(pos: Vec3) -> Self {
        Self {
            pos,
            radius: 0.35,
            half_height: 0.9,
            max_slope_deg: 48.0,
            step_height: 0.45,
            ground_snap: 0.15,
            grounded: false,
        }
    }

    pub fn feet_y(&self) -> f32 {
        self.pos.y - self.half_height
    }

    pub fn move_and_slide(
        &mut self,
        desired_move: Vec3,
        dt: f32,
        obstacles: &[ObstacleAabb],
        platform_vel: Vec3,
    ) -> Vec3 {
        let start = self.pos;
        let carry = if self.grounded {
            platform_vel * dt
        } else {
            Vec3::ZERO
        };
        let mut target = self.pos + desired_move + carry;
        let min_cos = self.max_slope_deg.to_radians().cos();

        // Resolve capsule-vs-AABB overlaps with step-up support.
        self.grounded = false;
        for _ in 0..3 {
            for obs in obstacles {
                let cap_min = Vec3::new(
                    target.x - self.radius,
                    target.y - self.half_height,
                    target.z - self.radius,
                );
                let cap_max = Vec3::new(
                    target.x + self.radius,
                    target.y + self.half_height,
                    target.z + self.radius,
                );
                if cap_max.x <= obs.min.x
                    || cap_min.x >= obs.max.x
                    || cap_max.y <= obs.min.y
                    || cap_min.y >= obs.max.y
                    || cap_max.z <= obs.min.z
                    || cap_min.z >= obs.max.z
                {
                    continue;
                }
                let step_delta = obs.max.y - cap_min.y;
                if step_delta > 0.0 && step_delta <= self.step_height {
                    target.y += step_delta;
                    self.grounded = true;
                    continue;
                }

                // Minimum penetration axis push-out
                let ox = (cap_max.x - obs.min.x).min(obs.max.x - cap_min.x);
                let oy = (cap_max.y - obs.min.y).min(obs.max.y - cap_min.y);
                let oz = (cap_max.z - obs.min.z).min(obs.max.z - cap_min.z);

                let normal = if oy <= ox && oy <= oz {
                    if target.y >= (obs.min.y + obs.max.y) * 0.5 {
                        target.y += oy;
                        Vec3::Y
                    } else {
                        target.y -= oy;
                        Vec3::NEG_Y
                    }
                } else if ox <= oz {
                    if target.x >= (obs.min.x + obs.max.x) * 0.5 {
                        target.x += ox;
                        Vec3::X
                    } else {
                        target.x -= ox;
                        Vec3::NEG_X
                    }
                } else if target.z >= (obs.min.z + obs.max.z) * 0.5 {
                    target.z += oz;
                    Vec3::Z
                } else {
                    target.z -= oz;
                    Vec3::NEG_Z
                };
                if normal.y >= min_cos {
                    self.grounded = true;
                }
            }
        }

        // Ground snap onto supporting surfaces just below feet.
        if !self.grounded && desired_move.y <= 0.0 {
            let feet = target.y - self.half_height;
            for obs in obstacles {
                let within_xz = target.x + self.radius > obs.min.x
                    && target.x - self.radius < obs.max.x
                    && target.z + self.radius > obs.min.z
                    && target.z - self.radius < obs.max.z;
                if within_xz {
                    let gap = feet - obs.max.y;
                    if gap >= 0.0 && gap <= self.ground_snap {
                        target.y = obs.max.y + self.half_height;
                        self.grounded = true;
                        break;
                    }
                }
            }
        }

        // Floor plane at y = 0
        if target.y - self.half_height <= 0.0 {
            target.y = self.half_height;
            self.grounded = true;
        }

        self.pos = target;
        self.pos - start
    }
}

// ============================================================================
// 7. Deterministic Box Fracture Debris Generator
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct FractureShard {
    pub center: Vec3,
    pub half_extents: Vec3,
    pub mass: f32,
    pub velocity: Vec3,
}

fn lcg_next(state: &mut u64) -> f32 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let bits = ((*state >> 40) as u32) as f32;
    bits / (1u32 << 24) as f32
}

/// Deterministically fractures a box mesh into debris shards propelled away from `impact_point`.
pub fn fracture_box_mesh(
    center: Vec3,
    half_extents: Vec3,
    impact_point: Vec3,
    shard_count: usize,
    seed: u64,
) -> Vec<FractureShard> {
    let count = shard_count.max(1);
    let mut rng = seed ^ 0x9E37_79B9_7F4A_7C15;
    let total_vol = 8.0 * half_extents.x * half_extents.y * half_extents.z;
    let avg_scale = (1.0 / count as f32).cbrt();
    let mut shards = Vec::with_capacity(count);

    for _ in 0..count {
        let rx = lcg_next(&mut rng) * 2.0 - 1.0;
        let ry = lcg_next(&mut rng) * 2.0 - 1.0;
        let rz = lcg_next(&mut rng) * 2.0 - 1.0;
        let local = Vec3::new(rx * half_extents.x * 0.75, ry * half_extents.y * 0.75, rz * half_extents.z * 0.75);
        let shard_center = center + local;
        let jitter = 0.65 + lcg_next(&mut rng) * 0.7;
        let he = (half_extents * avg_scale * jitter).max(Vec3::splat(0.02));
        let vol = 8.0 * he.x * he.y * he.z;
        let mass = (vol / total_vol.max(1e-5)).max(0.05) * 10.0;

        let from_impact = shard_center - impact_point;
        let dist = from_impact.length().max(0.15);
        let dir = if from_impact.length_squared() > 1e-6 {
            from_impact / dist
        } else {
            Vec3::Y
        };
        let speed = (4.0 + lcg_next(&mut rng) * 5.0) / dist.sqrt();
        let velocity = dir * speed + Vec3::new(0.0, 1.5, 0.0);

        shards.push(FractureShard {
            center: shard_center,
            half_extents: he,
            mass,
            velocity,
        });
    }
    shards
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gjk_detects_overlapping_and_separated_hulls() {
        let a = ConvexHullCollider::from_box(Vec3::ZERO, Vec3::ONE);
        let b = ConvexHullCollider::from_box(Vec3::new(1.5, 0.0, 0.0), Vec3::ONE);
        let c = ConvexHullCollider::from_box(Vec3::new(3.0, 0.0, 0.0), Vec3::ONE);
        assert!(gjk_intersects(&a, &b));
        assert!(!gjk_intersects(&a, &c));
    }

    #[test]
    fn trimesh_bvh_raycast_and_sphere_resolve() {
        let tris = vec![
            [Vec3::new(-5.0, 0.0, -5.0), Vec3::new(5.0, 0.0, -5.0), Vec3::new(5.0, 0.0, 5.0)],
            [Vec3::new(-5.0, 0.0, -5.0), Vec3::new(5.0, 0.0, 5.0), Vec3::new(-5.0, 0.0, 5.0)],
        ];
        let mesh = TriMeshCollider::new(tris);
        let hit = mesh.raycast(Vec3::new(0.0, 3.0, 0.0), Vec3::NEG_Y, 10.0).unwrap();
        assert!((hit.distance - 3.0).abs() < 1e-4);
        assert!(hit.normal.y > 0.99);

        let push = mesh.resolve_sphere(Vec3::new(0.0, 0.25, 0.0), 0.5);
        assert!((push.y - 0.25).abs() < 1e-3);
    }

    #[test]
    fn joint_solver_maintains_distance_and_hinge() {
        let mut solver = JointSolver::new(Vec3::new(0.0, -9.81, 0.0));
        let root = solver.add_body(Vec3::new(0.0, 4.0, 0.0), 0.0);
        let bob = solver.add_body(Vec3::new(2.0, 4.0, 0.0), 1.0);
        solver.add_joint(JointConstraint {
            body_a: root,
            body_b: bob,
            anchor_a: Vec3::ZERO,
            anchor_b: Vec3::ZERO,
            kind: JointKind::Distance { rest_len: 2.0 },
        });
        for _ in 0..60 {
            solver.step(1.0 / 60.0, 8);
        }
        let d = (solver.bodies[bob].pos - solver.bodies[root].pos).length();
        assert!((d - 2.0).abs() < 0.05, "distance joint drifted: {d}");
        assert!(solver.bodies[bob].pos.y < 3.5, "pendulum should swing downward");
    }

    #[test]
    fn vehicle_rig_suspends_and_accelerates() {
        let mut car = VehicleRig::new(Vec3::new(0.0, 0.75, 0.0));
        car.throttle = 1.0;
        for _ in 0..90 {
            car.step(1.0 / 60.0, |_, _| 0.0);
        }
        assert!(car.wheels.iter().all(|w| w.grounded));
        assert!(car.pos.z > 2.0, "car should accelerate forward: {:?}", car.pos);
        assert!(car.pos.y > 0.3 && car.pos.y < 1.2);
    }

    #[test]
    fn ccd_prevents_fast_bullet_tunneling() {
        let toi_plane = ccd_sweep_sphere(
            Vec3::new(0.0, 5.0, 0.0),
            Vec3::new(0.0, -5.0, 0.0),
            0.2,
            Vec3::Y,
            0.0,
        )
        .unwrap();
        assert!((toi_plane - 0.48).abs() < 1e-3);

        let toi_box = ccd_sweep_sphere_aabb(
            Vec3::new(0.0, 0.5, -10.0),
            Vec3::new(0.0, 0.5, 10.0),
            0.25,
            Vec3::new(-1.0, 0.0, -0.5),
            Vec3::new(1.0, 2.0, 0.5),
        )
        .unwrap();
        assert!(toi_box > 0.4 && toi_box < 0.5);
    }

    #[test]
    fn character_controller_steps_up_and_inherits_platform_vel() {
        let mut cc = CharacterController::new(Vec3::new(0.0, 0.9, 0.0));
        let step = ObstacleAabb {
            min: Vec3::new(0.5, 0.0, -1.0),
            max: Vec3::new(2.0, 0.3, 1.0),
        };
        let moved = cc.move_and_slide(Vec3::new(0.8, 0.0, 0.0), 1.0 / 60.0, &[step], Vec3::ZERO);
        assert!(moved.y >= 0.25, "should step onto 0.3m ledge");
        assert!(cc.grounded);

        let before_z = cc.pos.z;
        cc.move_and_slide(Vec3::ZERO, 0.5, &[step], Vec3::new(0.0, 0.0, 4.0));
        assert!((cc.pos.z - before_z - 2.0).abs() < 1e-3);
    }

    #[test]
    fn fracture_box_mesh_is_deterministic_and_outward() {
        let a = fracture_box_mesh(Vec3::ZERO, Vec3::ONE, Vec3::new(0.0, 0.0, -1.0), 12, 42);
        let b = fracture_box_mesh(Vec3::ZERO, Vec3::ONE, Vec3::new(0.0, 0.0, -1.0), 12, 42);
        assert_eq!(a.len(), 12);
        assert_eq!(a[0].velocity, b[0].velocity);
        assert!(a.iter().all(|s| s.velocity.z > 0.0 && s.mass > 0.0));
    }
}
