//! Extended physics: Convex Hull GJK, TriMesh BVH raycast & sphere collision,
//! iterative JointSolver (Distance/BallSocket/Hinge), 4-wheel raycast VehicleRig,
//! analytic Continuous Collision Detection (CCD), CharacterController move-and-slide,
//! and deterministic box fracture debris generation.

use crate::animation::{JointPose, Skeleton};
use glam::{Mat4, Quat, Vec3};

// ============================================================================
// 1. ConvexHullCollider + GJK Intersection & EPA Penetration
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

    pub fn aabb(&self) -> (Vec3, Vec3) {
        if self.vertices.is_empty() {
            return (Vec3::ZERO, Vec3::ZERO);
        }
        let mut min = self.vertices[0];
        let mut max = self.vertices[0];
        for &v in self.vertices.iter().skip(1) {
            min = min.min(v);
            max = max.max(v);
        }
        (min, max)
    }

    pub fn center(&self) -> Vec3 {
        if self.vertices.is_empty() {
            return Vec3::ZERO;
        }
        let sum: Vec3 = self.vertices.iter().copied().sum();
        sum / self.vertices.len() as f32
    }

    /// Resolve sphere overlap against this convex hull, returning `(push_out, outward_normal)`.
    pub fn resolve_sphere(&self, center: Vec3, radius: f32) -> Option<(Vec3, Vec3)> {
        self.resolve_capsule(center, center, radius)
    }

    /// Resolve capsule segment `[seg_a, seg_b]` of `radius` against this convex hull.
    /// Returns `Some((push_out, normal))` where `normal` points from the hull toward the capsule.
    pub fn resolve_capsule(&self, seg_a: Vec3, seg_b: Vec3, radius: f32) -> Option<(Vec3, Vec3)> {
        if self.vertices.is_empty() {
            return None;
        }
        let (hmin, hmax) = self.aabb();
        let smin = seg_a.min(seg_b) - Vec3::splat(radius + 1e-4);
        let smax = seg_a.max(seg_b) + Vec3::splat(radius + 1e-4);
        if smax.x < hmin.x
            || smin.x > hmax.x
            || smax.y < hmin.y
            || smin.y > hmax.y
            || smax.z < hmin.z
            || smin.z > hmax.z
        {
            return None;
        }

        let seg_support = |d: Vec3| -> Vec3 {
            if seg_a.dot(d) >= seg_b.dot(d) {
                seg_a
            } else {
                seg_b
            }
        };
        let minkowski_diff = |d: Vec3| -> (Vec3, Vec3, Vec3) {
            let sa = seg_support(d);
            let sb = self.support(-d);
            (sa - sb, sa, sb)
        };

        let hull_center = self.center();
        let seg_mid = (seg_a + seg_b) * 0.5;
        let mut dir = seg_mid - hull_center;
        if dir.length_squared() < 1e-10 {
            dir = Vec3::Y;
        }

        let mut simplex: Vec<(Vec3, Vec3, Vec3)> = Vec::with_capacity(4);
        let first = minkowski_diff(dir);
        simplex.push(first);
        dir = -first.0;

        let mut intersects = false;
        if dir.length_squared() < 1e-10 {
            intersects = true;
        } else {
            for _ in 0..32 {
                let p = minkowski_diff(dir);
                if p.0.dot(dir) < 0.0 {
                    // Separated along `dir` — refine closest points between simplex and origin.
                    break;
                }
                simplex.push(p);
                let mut raw: Vec<Vec3> = simplex.iter().map(|s| s.0).collect();
                let prev_len = raw.len();
                let hit = handle_simplex(&mut raw, &mut dir);
                // Sync simplex to kept vertices
                simplex.retain(|s| raw.iter().any(|r| (*r - s.0).length_squared() < 1e-12));
                if simplex.len() > prev_len {
                    simplex.truncate(raw.len());
                }
                if hit || dir.length_squared() < 1e-10 {
                    intersects = true;
                    break;
                }
            }
        }

        if !intersects {
            // Find closest point on final simplex (1, 2, or 3 vertices) to origin,
            // or refine via GJK distance iteration for exact closest-point distance.
            let mut dist_simplex: Vec<(Vec3, Vec3, Vec3)> = Vec::with_capacity(4);
            let init_d = (seg_mid - hull_center).normalize_or_zero();
            let init_d = if init_d.length_squared() > 0.5 { init_d } else { Vec3::Y };
            dist_simplex.push(minkowski_diff(-init_d));
            for _ in 0..24 {
                let pts: Vec<Vec3> = dist_simplex.iter().map(|s| s.0).collect();
                let (closest, bary) = closest_origin_on_simplex(&pts);
                if closest.length_squared() < 1e-10 {
                    intersects = true;
                    simplex = std::mem::take(&mut dist_simplex);
                    break;
                }
                let d_new = -closest;
                let p = minkowski_diff(d_new);
                let cur_dist_sq = closest.length_squared();
                if cur_dist_sq - p.0.dot(closest) <= 1e-6 * cur_dist_sq.max(1.0)
                    || dist_simplex.iter().any(|s| (s.0 - p.0).length_squared() < 1e-10)
                {
                    let dist = cur_dist_sq.sqrt();
                    if dist >= radius {
                        return None;
                    }
                    // `closest` = seg_pt - hull_pt, so it points from hull toward segment.
                    let normal = (closest / dist).normalize_or_zero();
                    let normal = if normal.length_squared() > 0.5 {
                        normal
                    } else {
                        (seg_mid - hull_center).try_normalize().unwrap_or(Vec3::Y)
                    };
                    let _ = bary;
                    return Some((normal * (radius - dist), normal));
                }
                // Prune unused simplex vertices
                let mut next = Vec::with_capacity(4);
                for (idx, w) in bary.iter().enumerate() {
                    if *w > 1e-6 && idx < dist_simplex.len() {
                        next.push(dist_simplex[idx]);
                    }
                }
                if next.len() >= 4 {
                    next.pop();
                }
                next.push(p);
                dist_simplex = next;
            }
            if !intersects {
                let pts: Vec<Vec3> = dist_simplex.iter().map(|s| s.0).collect();
                let (closest, _) = closest_origin_on_simplex(&pts);
                let dist = closest.length();
                if dist >= radius {
                    return None;
                }
                let normal = if dist > 1e-6 {
                    closest / dist
                } else {
                    (seg_mid - hull_center).try_normalize().unwrap_or(Vec3::Y)
                };
                return Some((normal * (radius - dist), normal));
            }
        }

        // Segment intersects the convex hull: run EPA on `S - H` to get minimum push-out.
        let (mtd_normal, depth) = epa_minkowski_pushout(&simplex, &minkowski_diff)
            .unwrap_or_else(|| {
                let n = (seg_mid - hull_center).try_normalize().unwrap_or(Vec3::Y);
                let p_hull = self.support(n);
                let depth = (p_hull - seg_support(-n)).dot(n).max(0.0);
                (-n, depth)
            });
        // `mtd_normal` points outward from `S - H` toward the closest boundary face,
        // so pushing `S` out of `H` moves along `-mtd_normal`.
        let mut normal = -mtd_normal;
        if normal.dot(seg_mid - hull_center) < 0.0 && depth < 1e-4 {
            normal = -normal;
        }
        let total = depth + radius;
        Some((normal * total, normal))
    }

    /// Raycast against this convex hull in hull-local space using GJK ray marching.
    /// Returns `Some((t, outward_normal))` for `t in [0, max_dist]`.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<(f32, Vec3)> {
        if self.vertices.is_empty()
            || !origin.is_finite()
            || !dir.is_finite()
            || !max_dist.is_finite()
            || max_dist < 0.0
            || origin.abs().max_element() > 1.0e12
            || max_dist > 1.0e12
        {
            return None;
        }
        let rd = dir.try_normalize()?;
        if !rd.is_finite() {
            return None;
        }
        let (bmin, bmax) = self.aabb();
        let box_aabb = Aabb { min: bmin, max: bmax };
        if !box_aabb.intersects_ray(origin, rd, max_dist) {
            return None;
        }

        // Gino van den Bergen GJK-raycast
        let mut lambda = 0.0f32;
        let mut x = origin;
        let mut n = -rd;
        let mut simplex: Vec<Vec3> = Vec::with_capacity(4);
        let center = self.center();
        let mut v = x - center;
        if v.length_squared() < 1e-10 {
            return Some((0.0, -rd));
        }

        for _ in 0..48 {
            let p = self.support(v);
            let w = x - p;
            if v.dot(w) > 0.0 {
                let v_dot_r = v.dot(rd);
                if v_dot_r >= -1e-8 {
                    return None;
                }
                lambda -= v.dot(w) / v_dot_r;
                if lambda > max_dist {
                    return None;
                }
                x = origin + rd * lambda;
                n = v.normalize_or_zero();
            }
            if !simplex.iter().any(|s| (*s - p).length_squared() < 1e-10) {
                if simplex.len() >= 4 {
                    simplex.remove(0);
                }
                simplex.push(p);
            }
            let rel: Vec<Vec3> = simplex.iter().map(|&s| x - s).collect();
            let (closest, bary) = closest_origin_on_simplex(&rel);
            let mut next = Vec::with_capacity(4);
            for (idx, weight) in bary.iter().enumerate() {
                if *weight > 1e-6 && idx < simplex.len() {
                    next.push(simplex[idx]);
                }
            }
            simplex = next;
            v = closest;
            if v.length_squared() < 1e-9 {
                let out_n = if n.length_squared() > 0.5 { n } else { -rd };
                return Some((lambda.max(0.0), out_n));
            }
        }
        None
    }
}

fn closest_origin_on_simplex(pts: &[Vec3]) -> (Vec3, Vec<f32>) {
    match pts.len() {
        0 => (Vec3::ZERO, Vec::new()),
        1 => (pts[0], vec![1.0]),
        2 => {
            let a = pts[0];
            let b = pts[1];
            let ab = b - a;
            let len_sq = ab.length_squared();
            if len_sq < 1e-12 {
                return (a, vec![1.0, 0.0]);
            }
            let t = (-a.dot(ab) / len_sq).clamp(0.0, 1.0);
            (a + ab * t, vec![1.0 - t, t])
        }
        3 => {
            let a = pts[0];
            let b = pts[1];
            let c = pts[2];
            let closest = closest_point_on_triangle(Vec3::ZERO, a, b, c);
            // Approximate barycentric weights via sub-triangle areas along normal
            let ab = b - a;
            let ac = c - a;
            let n = ab.cross(ac);
            let n_sq = n.length_squared();
            if n_sq < 1e-12 {
                return (closest, vec![0.34, 0.33, 0.33]);
            }
            let u = ((b - closest).cross(c - closest)).dot(n) / n_sq;
            let v = ((c - closest).cross(a - closest)).dot(n) / n_sq;
            let w = 1.0 - u - v;
            (closest, vec![u.max(0.0), v.max(0.0), w.max(0.0)])
        }
        _ => {
            // Pick closest point across all 4 faces of tetrahedron
            let mut best = pts[0];
            let mut best_sq = best.length_squared();
            let mut best_bary = vec![1.0, 0.0, 0.0, 0.0];
            let faces = [[0, 1, 2], [0, 2, 3], [0, 3, 1], [1, 3, 2]];
            for f in faces {
                let p = closest_point_on_triangle(Vec3::ZERO, pts[f[0]], pts[f[1]], pts[f[2]]);
                let d2 = p.length_squared();
                if d2 < best_sq {
                    best_sq = d2;
                    best = p;
                    best_bary = vec![0.0; 4];
                    best_bary[f[0]] = 0.34;
                    best_bary[f[1]] = 0.33;
                    best_bary[f[2]] = 0.33;
                }
            }
            (best, best_bary)
        }
    }
}

fn epa_minkowski_pushout(
    initial: &[(Vec3, Vec3, Vec3)],
    minkowski_diff: &impl Fn(Vec3) -> (Vec3, Vec3, Vec3),
) -> Option<(Vec3, f32)> {
    let mut poly: Vec<Vec3> = initial.iter().map(|s| s.0).collect();
    // Ensure we have a 4-vertex tetrahedron
    let dirs = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ];
    for d in dirs {
        if poly.len() >= 4 {
            break;
        }
        let p = minkowski_diff(d).0;
        if !poly.iter().any(|v| (*v - p).length_squared() < 1e-8) {
            poly.push(p);
        }
    }
    if poly.len() < 4 {
        return None;
    }
    let mut faces: Vec<[usize; 3]> = vec![[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]];
    let centroid = (poly[0] + poly[1] + poly[2] + poly[3]) * 0.25;
    for f in &mut faces {
        let ab = poly[f[1]] - poly[f[0]];
        let ac = poly[f[2]] - poly[f[0]];
        let n = ab.cross(ac);
        if n.dot(poly[f[0]] - centroid) < 0.0 {
            f.swap(1, 2);
        }
    }

    let mut best_normal = Vec3::Y;
    let mut best_dist = 0.0f32;

    for _ in 0..32 {
        let mut min_dist = f32::INFINITY;
        let mut min_idx = 0usize;
        let mut min_n = Vec3::Y;
        for (idx, f) in faces.iter().enumerate() {
            let a = poly[f[0]];
            let b = poly[f[1]];
            let c = poly[f[2]];
            let n = (b - a).cross(c - a).normalize_or_zero();
            if n.length_squared() < 0.5 {
                continue;
            }
            let d = n.dot(a);
            let (n, d) = if d < 0.0 { (-n, -d) } else { (n, d) };
            if d < min_dist {
                min_dist = d;
                min_idx = idx;
                min_n = n;
            }
        }
        if !min_dist.is_finite() {
            break;
        }
        best_normal = min_n;
        best_dist = min_dist;

        let p = minkowski_diff(min_n).0;
        let p_dist = min_n.dot(p);
        if p_dist - min_dist < 1e-4 || poly.iter().any(|v| (*v - p).length_squared() < 1e-10) {
            return Some((best_normal, best_dist.max(0.0)));
        }

        let new_idx = poly.len();
        poly.push(p);

        // Remove faces visible from `p` and collect horizon edges.
        let mut edges: Vec<(usize, usize)> = Vec::new();
        let mut kept: Vec<[usize; 3]> = Vec::with_capacity(faces.len());
        for (fi, &f) in faces.iter().enumerate() {
            let a = poly[f[0]];
            let n = (poly[f[1]] - a).cross(poly[f[2]] - a);
            if fi == min_idx || n.dot(p - a) > 1e-6 {
                let tri_edges = [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])];
                for (ea, eb) in tri_edges {
                    if let Some(pos) = edges.iter().position(|&(ra, rb)| ra == eb && rb == ea) {
                        edges.swap_remove(pos);
                    } else {
                        edges.push((ea, eb));
                    }
                }
            } else {
                kept.push(f);
            }
        }
        if edges.is_empty() {
            return Some((best_normal, best_dist.max(0.0)));
        }
        for (ea, eb) in edges {
            let mut nf = [ea, eb, new_idx];
            let n = (poly[nf[1]] - poly[nf[0]]).cross(poly[nf[2]] - poly[nf[0]]);
            if n.dot(poly[nf[0]] - centroid) < 0.0 {
                nf.swap(1, 2);
            }
            kept.push(nf);
        }
        faces = kept;
    }
    Some((best_normal, best_dist.max(0.0)))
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

    fn intersects_ray(&self, origin: Vec3, dir: Vec3, max_t: f32) -> bool {
        let mut tmin = 0.0f32;
        let mut tmax = max_t;
        for axis in 0..3 {
            let d = dir[axis];
            let o = origin[axis];
            if d.abs() <= 1.0e-8 {
                if o < self.min[axis] || o > self.max[axis] {
                    return false;
                }
            } else {
                let inv = 1.0 / d;
                let mut t1 = (self.min[axis] - o) * inv;
                let mut t2 = (self.max[axis] - o) * inv;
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

    fn intersects_sphere(&self, center: Vec3, radius: f32) -> bool {
        let closest = center.clamp(self.min, self.max);
        (closest - center).length_squared() <= radius * radius
    }

    fn intersects_aabb(&self, min: Vec3, max: Vec3) -> bool {
        self.max.x >= min.x
            && self.min.x <= max.x
            && self.max.y >= min.y
            && self.min.y <= max.y
            && self.max.z >= min.z
            && self.min.z <= max.z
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
        let triangles: Vec<[Vec3; 3]> = triangles
            .into_iter()
            .filter(|t| {
                t[0].is_finite()
                    && t[1].is_finite()
                    && t[2].is_finite()
                    && (t[1] - t[0]).cross(t[2] - t[0]).length_squared() > 1.0e-12
            })
            .collect();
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
        if self.nodes.is_empty()
            || !origin.is_finite()
            || !dir.is_finite()
            || !max_dist.is_finite()
            || max_dist <= 0.0
            || origin.abs().max_element() > 1.0e12
            || max_dist > 1.0e12
        {
            return None;
        }
        let d = dir.try_normalize()?;
        if !d.is_finite() {
            return None;
        }
        let mut best: Option<TriRayHit> = None;
        let mut best_t = max_dist;
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            match &self.nodes[ni] {
                BvhNode::Leaf {
                    bounds,
                    tri_indices,
                } => {
                    if !bounds.intersects_ray(origin, d, best_t) {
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
                    if bounds.intersects_ray(origin, d, best_t) {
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

    /// World-space bounding box of this triangle mesh, if non-empty.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let first = self.nodes.first()?;
        let b = match first {
            BvhNode::Leaf { bounds, .. } | BvhNode::Internal { bounds, .. } => *bounds,
        };
        Some((b.min, b.max))
    }

    /// Collect all triangle indices whose triangle AABB (or leaf bounds) intersects `[min, max]`.
    pub fn query_aabb(&self, min: Vec3, max: Vec3, out_tris: &mut Vec<usize>) {
        out_tris.clear();
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            match &self.nodes[ni] {
                BvhNode::Leaf {
                    bounds,
                    tri_indices,
                } => {
                    if !bounds.intersects_aabb(min, max) {
                        continue;
                    }
                    for &ti in tri_indices {
                        let ta = Aabb::from_tri(self.triangles[ti]);
                        if ta.intersects_aabb(min, max) {
                            out_tris.push(ti);
                        }
                    }
                }
                BvhNode::Internal {
                    bounds,
                    left,
                    right,
                } => {
                    if bounds.intersects_aabb(min, max) {
                        stack.push(*left);
                        stack.push(*right);
                    }
                }
            }
        }
    }

    /// Resolve capsule segment `[seg_a, seg_b]` of `radius` against the BVH triangles.
    /// Returns `(total_push_out, dominant_contact_normal)`.
    pub fn resolve_capsule(&self, seg_a: Vec3, seg_b: Vec3, radius: f32) -> (Vec3, Option<Vec3>) {
        if self.nodes.is_empty() {
            return (Vec3::ZERO, None);
        }
        let mut cur_a = seg_a;
        let mut cur_b = seg_b;
        let pad = Vec3::splat(radius + 0.05);
        let qmin = cur_a.min(cur_b) - pad;
        let qmax = cur_a.max(cur_b) + pad;
        let mut candidates = Vec::new();
        self.query_aabb(qmin, qmax, &mut candidates);

        let mut best_normal: Option<Vec3> = None;
        let mut best_pen = 0.0f32;

        for _ in 0..3 {
            let mut moved = false;
            for &ti in &candidates {
                let tri = self.triangles[ti];
                let (p_seg, p_tri) = closest_point_segment_triangle(cur_a, cur_b, tri);
                let delta = p_seg - p_tri;
                let dist_sq = delta.length_squared();
                if dist_sq < radius * radius {
                    let dist = dist_sq.sqrt();
                    let normal = if dist > 1e-6 {
                        delta / dist
                    } else {
                        let mut fnrm = (tri[1] - tri[0]).cross(tri[2] - tri[0]).normalize_or_zero();
                        let mid = (cur_a + cur_b) * 0.5;
                        if fnrm.dot(mid - p_tri) < 0.0 {
                            fnrm = -fnrm;
                        }
                        if fnrm.length_squared() > 0.5 {
                            fnrm
                        } else {
                            Vec3::Y
                        }
                    };
                    let pen = radius - dist;
                    let push = normal * pen;
                    cur_a += push;
                    cur_b += push;
                    moved = true;
                    if pen > best_pen {
                        best_pen = pen;
                        best_normal = Some(normal);
                    }
                }
            }
            if !moved {
                break;
            }
        }
        (cur_a - seg_a, best_normal)
    }

    /// Sweep capsule `[start_a, start_b]` along `delta` against the triangle mesh BVH.
    /// Returns `Some((toi, hit_point, hit_normal))` for earliest `toi in [0, 1]`.
    pub fn sweep_capsule(
        &self,
        start_a: Vec3,
        start_b: Vec3,
        delta: Vec3,
        radius: f32,
    ) -> Option<(f32, Vec3, Vec3)> {
        if self.nodes.is_empty() {
            return None;
        }
        let end_a = start_a + delta;
        let end_b = start_b + delta;
        let pad = Vec3::splat(radius + 0.05);
        let qmin = start_a.min(start_b).min(end_a).min(end_b) - pad;
        let qmax = start_a.max(start_b).max(end_a).max(end_b) + pad;
        let mut candidates = Vec::new();
        self.query_aabb(qmin, qmax, &mut candidates);
        if candidates.is_empty() {
            return None;
        }

        let hit_at = |t: f32| -> Option<(Vec3, Vec3)> {
            let off = delta * t;
            let sa = start_a + off;
            let sb = start_b + off;
            let mut closest_hit: Option<(f32, Vec3, Vec3)> = None;
            for &ti in &candidates {
                let tri = self.triangles[ti];
                let (p_seg, p_tri) = closest_point_segment_triangle(sa, sb, tri);
                let d_vec = p_seg - p_tri;
                let d_sq = d_vec.length_squared();
                if d_sq <= radius * radius {
                    let d = d_sq.sqrt();
                    let n = if d > 1e-6 {
                        d_vec / d
                    } else {
                        let mut fnrm = (tri[1] - tri[0]).cross(tri[2] - tri[0]).normalize_or_zero();
                        if fnrm.dot((sa + sb) * 0.5 - p_tri) < 0.0 {
                            fnrm = -fnrm;
                        }
                        if fnrm.length_squared() > 0.5 { fnrm } else { Vec3::Y }
                    };
                    if closest_hit.is_none_or(|(bd, _, _)| d < bd) {
                        closest_hit = Some((d, p_tri, n));
                    }
                }
            }
            closest_hit.map(|(_, pt, n)| (pt, n))
        };

        if let Some((pt, n)) = hit_at(0.0) {
            return Some((0.0, pt, n));
        }

        let steps = ((delta.length() / (radius * 0.35).max(0.05)).ceil() as usize).clamp(1, 32);
        let mut prev_t = 0.0f32;
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            if let Some((mut best_pt, mut best_n)) = hit_at(t) {
                let mut lo = prev_t;
                let mut hi = t;
                for _ in 0..10 {
                    let mid = 0.5 * (lo + hi);
                    if let Some((pt, n)) = hit_at(mid) {
                        hi = mid;
                        best_pt = pt;
                        best_n = n;
                    } else {
                        lo = mid;
                    }
                }
                return Some((hi, best_pt, best_n));
            }
            prev_t = t;
        }
        None
    }
}

pub(crate) fn closest_points_segment_segment(
    p1: Vec3,
    q1: Vec3,
    p2: Vec3,
    q2: Vec3,
) -> (Vec3, Vec3) {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);

    let (s, t) = if a <= 1e-8 && e <= 1e-8 {
        (0.0, 0.0)
    } else if a <= 1e-8 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-8 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom != 0.0 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    (p1 + d1 * s, p2 + d2 * t)
}

pub(crate) fn closest_point_segment_triangle(
    seg_a: Vec3,
    seg_b: Vec3,
    tri: [Vec3; 3],
) -> (Vec3, Vec3) {
    // Check if segment intersects triangle interior directly
    let seg = seg_b - seg_a;
    let seg_len = seg.length();
    if seg_len > 1e-6 {
        let dir = seg / seg_len;
        let e1 = tri[1] - tri[0];
        let e2 = tri[2] - tri[0];
        let h = dir.cross(e2);
        let a = e1.dot(h);
        if a.abs() > 1e-7 {
            let f = 1.0 / a;
            let s = seg_a - tri[0];
            let u = f * s.dot(h);
            if (0.0..=1.0).contains(&u) {
                let q = s.cross(e1);
                let v = f * dir.dot(q);
                if v >= 0.0 && u + v <= 1.0 {
                    let t = f * e2.dot(q);
                    if t >= 0.0 && t <= seg_len {
                        let p = seg_a + dir * t;
                        return (p, p);
                    }
                }
            }
        }
    }

    // Endpoints vs triangle
    let c_a = closest_point_on_triangle(seg_a, tri[0], tri[1], tri[2]);
    let mut best_seg = seg_a;
    let mut best_tri = c_a;
    let mut best_d2 = (seg_a - c_a).length_squared();

    let c_b = closest_point_on_triangle(seg_b, tri[0], tri[1], tri[2]);
    let d2_b = (seg_b - c_b).length_squared();
    if d2_b < best_d2 {
        best_d2 = d2_b;
        best_seg = seg_b;
        best_tri = c_b;
    }

    // Segment vs triangle edges
    let edges = [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])];
    for (ea, eb) in edges {
        let (ps, pt) = closest_points_segment_segment(seg_a, seg_b, ea, eb);
        let d2 = (ps - pt).length_squared();
        if d2 < best_d2 {
            best_d2 = d2;
            best_seg = ps;
            best_tri = pt;
        }
    }
    (best_seg, best_tri)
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

pub(crate) fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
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

#[derive(Clone, Copy, Debug, Default)]
struct HingeRestState {
    rest_radius: f32,
    ref_dir: Vec3,
    ortho: Vec3,
}

fn hinge_axis(axis: Vec3) -> Vec3 {
    let ax = axis.normalize_or_zero();
    if ax.length_squared() > 0.5 {
        ax
    } else {
        Vec3::Y
    }
}

#[derive(Clone, Debug, Default)]
pub struct JointSolver {
    pub bodies: Vec<JointBody>,
    pub joints: Vec<JointConstraint>,
    pub gravity: Vec3,
    hinge_rest: Vec<Option<HingeRestState>>,
}

impl JointSolver {
    pub fn new(gravity: Vec3) -> Self {
        Self {
            bodies: Vec::new(),
            joints: Vec::new(),
            gravity,
            hinge_rest: Vec::new(),
        }
    }

    fn compute_hinge_rest(&self, j: &JointConstraint) -> Option<HingeRestState> {
        let JointKind::Hinge { axis, .. } = j.kind else {
            return None;
        };
        let ba = self.bodies.get(j.body_a)?;
        let bb = self.bodies.get(j.body_b)?;
        let ax = hinge_axis(axis);
        let pa = ba.pos + j.anchor_a;
        let pb = bb.pos + j.anchor_b;
        let diff = pb - pa;
        let planar = diff - ax * diff.dot(ax);
        let rest_radius = planar.length();
        let ref_dir = if rest_radius > 1e-5 {
            planar / rest_radius
        } else if ax.x.abs() < 0.9 {
            ax.cross(Vec3::X).normalize()
        } else {
            ax.cross(Vec3::Y).normalize()
        };
        let ortho = ax.cross(ref_dir).normalize();
        Some(HingeRestState {
            rest_radius,
            ref_dir,
            ortho,
        })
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
        let rest = self.compute_hinge_rest(&joint);
        self.joints.push(joint);
        if self.hinge_rest.len() + 1 < self.joints.len() {
            self.hinge_rest.resize(self.joints.len() - 1, None);
        }
        self.hinge_rest.push(rest);
    }

    pub fn step(&mut self, dt: f32, iterations: u32) {
        if dt <= 0.0 {
            return;
        }
        if self.hinge_rest.len() > self.joints.len() {
            self.hinge_rest.truncate(self.joints.len());
        }
        if self.hinge_rest.len() < self.joints.len() {
            self.hinge_rest.resize(self.joints.len(), None);
        }
        for idx in 0..self.joints.len() {
            if matches!(self.joints[idx].kind, JointKind::Hinge { .. })
                && self.hinge_rest[idx].is_none()
            {
                self.hinge_rest[idx] = self.compute_hinge_rest(&self.joints[idx]);
            }
        }

        let prev_pos: Vec<Vec3> = self.bodies.iter().map(|b| b.pos).collect();
        for b in &mut self.bodies {
            if b.inv_mass > 0.0 {
                b.vel += self.gravity * dt;
                b.pos += b.vel * dt;
            }
        }

        // Track hinge limit contacts for post-step inelastic velocity projection:
        // (tangent, limit_sign (-1 = min_angle, +1 = max_angle), large_snap)
        let mut limit_hits: Vec<Option<(Vec3, i8, bool)>> = vec![None; self.joints.len()];

        for _ in 0..iterations.max(1) {
            for (ji, j) in self.joints.iter().enumerate() {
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
                        let ax = hinge_axis(axis);
                        // 1. Project out motion along the hinge axis so pa and pb stay coplanar.
                        let axial = ax * diff.dot(ax);
                        self.bodies[j.body_a].pos += axial * (wa / w_sum);
                        self.bodies[j.body_b].pos -= axial * (wb / w_sum);

                        let rest = self.hinge_rest[ji].unwrap_or_else(|| {
                            let ref_dir = if ax.x.abs() < 0.9 {
                                ax.cross(Vec3::X).normalize()
                            } else {
                                ax.cross(Vec3::Y).normalize()
                            };
                            let ortho = ax.cross(ref_dir).normalize();
                            HingeRestState {
                                rest_radius: 0.0,
                                ref_dir,
                                ortho,
                            }
                        });

                        let pa = self.bodies[j.body_a].pos + j.anchor_a;
                        let pb = self.bodies[j.body_b].pos + j.anchor_b;
                        let d_now = pb - pa;
                        let planar = d_now - ax * d_now.dot(ax);

                        if rest.rest_radius <= 1e-5 {
                            // 2a. Coincident pivot: maintain pb == pa in the hinge plane.
                            self.bodies[j.body_a].pos += planar * (wa / w_sum);
                            self.bodies[j.body_b].pos -= planar * (wb / w_sum);
                        } else {
                            // 2b. Maintain radial distance rest_radius in the hinge plane.
                            let r = planar.length();
                            if r > 1e-6 {
                                let radial_err = r - rest.rest_radius;
                                let radial_corr = (planar / r) * radial_err;
                                self.bodies[j.body_a].pos += radial_corr * (wa / w_sum);
                                self.bodies[j.body_b].pos -= radial_corr * (wb / w_sum);
                            } else {
                                let radial_corr = rest.ref_dir * rest.rest_radius;
                                self.bodies[j.body_a].pos -= radial_corr * (wa / w_sum);
                                self.bodies[j.body_b].pos += radial_corr * (wb / w_sum);
                            }

                            // 3. Enforce angular limits in the plane perpendicular to axis.
                            let pa2 = self.bodies[j.body_a].pos + j.anchor_a;
                            let pb2 = self.bodies[j.body_b].pos + j.anchor_b;
                            let d2 = pb2 - pa2;
                            let planar2 = d2 - ax * d2.dot(ax);
                            let r2 = planar2.length();
                            if r2 > 1e-6 {
                                let (lo, hi) = if min_angle <= max_angle {
                                    (min_angle, max_angle)
                                } else {
                                    (max_angle, min_angle)
                                };
                                let angle =
                                    planar2.dot(rest.ortho).atan2(planar2.dot(rest.ref_dir));
                                let clamped = angle.clamp(lo, hi);
                                let err_ang = clamped - angle;
                                if err_ang.abs() > 1e-5 {
                                    let target_planar = (rest.ref_dir * clamped.cos()
                                        + rest.ortho * clamped.sin())
                                        * rest.rest_radius;
                                    let delta = target_planar - planar2;
                                    self.bodies[j.body_a].pos -= delta * (wa / w_sum);
                                    self.bodies[j.body_b].pos += delta * (wb / w_sum);
                                    let tangent = (-rest.ref_dir * clamped.sin()
                                        + rest.ortho * clamped.cos())
                                    .normalize();
                                    let limit_sign = if angle < lo { -1i8 } else { 1i8 };
                                    let prev_large =
                                        limit_hits[ji].is_some_and(|(_, _, big)| big);
                                    limit_hits[ji] = Some((
                                        tangent,
                                        limit_sign,
                                        prev_large || err_ang.abs() > 0.05,
                                    ));
                                }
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

        // Prevent PBD positional limit snaps from injecting artificial rebound velocity.
        for (ji, j) in self.joints.iter().enumerate() {
            let Some((tangent, limit_sign, large_snap)) = limit_hits[ji] else {
                continue;
            };
            if j.body_a >= self.bodies.len() || j.body_b >= self.bodies.len() {
                continue;
            }
            let wa = self.bodies[j.body_a].inv_mass;
            let wb = self.bodies[j.body_b].inv_mass;
            let w_sum = wa + wb;
            if w_sum <= 1e-8 {
                continue;
            }
            let v_rel = self.bodies[j.body_b].vel - self.bodies[j.body_a].vel;
            if large_snap {
                if let JointKind::Hinge { axis, .. } = j.kind {
                    let ax = hinge_axis(axis);
                    let v_planar = v_rel - ax * v_rel.dot(ax);
                    self.bodies[j.body_a].vel += v_planar * (wa / w_sum);
                    self.bodies[j.body_b].vel -= v_planar * (wb / w_sum);
                }
            } else {
                let vt = v_rel.dot(tangent);
                let pushing_limit = (limit_sign < 0 && vt < 0.0) || (limit_sign > 0 && vt > 0.0);
                if pushing_limit {
                    let dv = tangent * vt;
                    self.bodies[j.body_a].vel += dv * (wa / w_sum);
                    self.bodies[j.body_b].vel -= dv * (wb / w_sum);
                }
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
// 6. CharacterController (Swept-capsule 3D move-and-slide, slopes, stairs,
//    crouch/headroom, mantle, vault, cover detection)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct ObstacleAabb {
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharacterStance {
    Standing,
    Crouching,
    Mantling,
    Vaulting,
    InCover,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParkourAction {
    pub kind: CharacterStance,
    pub start_pos: Vec3,
    pub apex_pos: Vec3,
    pub end_pos: Vec3,
    pub ledge_normal: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverInfo {
    pub wall_normal: Vec3,
    pub cover_height: f32,
    pub is_low_cover: bool,
    pub can_peek_over: bool,
    pub can_peek_left: bool,
    pub can_peek_right: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CharacterCollisionWorld<'a> {
    pub obstacles: &'a [ObstacleAabb],
    pub trimeshes: &'a [&'a TriMeshCollider],
    pub hulls: &'a [&'a ConvexHullCollider],
    pub floor_y: Option<f32>,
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
    pub standing_half_height: f32,
    pub crouch_half_height: f32,
    pub crouching: bool,
    pub step_down_height: f32,
    pub mantle_max_height: f32,
    pub vault_max_depth: f32,
    pub stance: CharacterStance,
    pub ground_normal: Vec3,
    pub cover: Option<CoverInfo>,
    pub floor_y_limit: Option<f32>,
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
            standing_half_height: 0.9,
            crouch_half_height: 0.52,
            crouching: false,
            step_down_height: 0.45,
            mantle_max_height: 1.85,
            vault_max_depth: 1.25,
            stance: CharacterStance::Standing,
            ground_normal: Vec3::Y,
            cover: None,
            floor_y_limit: Some(0.0),
        }
    }

    pub fn feet_y(&self) -> f32 {
        self.pos.y - self.half_height
    }

    pub fn capsule_segment_at(&self, center: Vec3, half_height: f32) -> (Vec3, Vec3) {
        let half_seg = (half_height - self.radius).max(0.0);
        (center - Vec3::Y * half_seg, center + Vec3::Y * half_seg)
    }

    fn resolve_capsule_against_aabb(
        center: Vec3,
        radius: f32,
        half_height: f32,
        obs: &ObstacleAabb,
    ) -> Option<(Vec3, Vec3)> {
        let half_seg = (half_height - radius).max(0.0);
        let seg_a_y = center.y - half_seg;
        let seg_b_y = center.y + half_seg;
        let y_seg = if seg_b_y < obs.min.y {
            seg_b_y
        } else if seg_a_y > obs.max.y {
            seg_a_y
        } else {
            0.5 * (seg_a_y.max(obs.min.y) + seg_b_y.min(obs.max.y))
        };
        let p_seg = Vec3::new(center.x, y_seg, center.z);
        let p_box = p_seg.clamp(obs.min, obs.max);
        let delta = p_seg - p_box;
        let dist_sq = delta.length_squared();
        if dist_sq >= radius * radius {
            return None;
        }
        if dist_sq > 1e-10 {
            let dist = dist_sq.sqrt();
            let normal = delta / dist;
            let pen = radius - dist;
            return Some((normal * pen, normal));
        }

        // Deep overlap: segment inside AABB — minimum penetration axis push-out
        let cap_min = Vec3::new(center.x - radius, center.y - half_height, center.z - radius);
        let cap_max = Vec3::new(center.x + radius, center.y + half_height, center.z + radius);
        let ox = (cap_max.x - obs.min.x).min(obs.max.x - cap_min.x);
        let oy = (cap_max.y - obs.min.y).min(obs.max.y - cap_min.y);
        let oz = (cap_max.z - obs.min.z).min(obs.max.z - cap_min.z);
        if oy <= ox && oy <= oz {
            let n = if center.y >= 0.5 * (obs.min.y + obs.max.y) {
                Vec3::Y
            } else {
                Vec3::NEG_Y
            };
            Some((n * oy, n))
        } else if ox <= oz {
            let n = if center.x >= 0.5 * (obs.min.x + obs.max.x) {
                Vec3::X
            } else {
                Vec3::NEG_X
            };
            Some((n * ox, n))
        } else {
            let n = if center.z >= 0.5 * (obs.min.z + obs.max.z) {
                Vec3::Z
            } else {
                Vec3::NEG_Z
            };
            Some((n * oz, n))
        }
    }

    fn resolve_world_capsule(
        &self,
        center: Vec3,
        half_height: f32,
        world: &CharacterCollisionWorld<'_>,
        min_cos: f32,
    ) -> (Vec3, Option<Vec3>, Option<Vec3>, bool) {
        let (cur, gn, wn, grounded, _) =
            self.resolve_world_capsule_with_contact(center, half_height, world, min_cos);
        (cur, gn, wn, grounded)
    }

    fn resolve_world_capsule_with_contact(
        &self,
        center: Vec3,
        half_height: f32,
        world: &CharacterCollisionWorld<'_>,
        min_cos: f32,
    ) -> (Vec3, Option<Vec3>, Option<Vec3>, bool, Option<f32>) {
        let mut cur = center;
        let mut grounded = false;
        let mut ground_normal: Option<Vec3> = None;
        let mut wall_normal: Option<Vec3> = None;
        let mut best_ground_y = -1.0f32;
        let mut max_contact_y: Option<f32> = None;
        let half_seg = (half_height - self.radius).max(0.0);

        let apply_push = |cur: &mut Vec3,
                          push: Vec3,
                          normal: Vec3,
                          grounded: &mut bool,
                          ground_normal: &mut Option<Vec3>,
                          wall_normal: &mut Option<Vec3>,
                          best_ground_y: &mut f32,
                          max_contact_y: &mut Option<f32>| {
            let pen = push.length();
            if pen <= 1e-6 {
                return;
            }
            if normal.y >= min_cos {
                let contact_y = cur.y - half_seg - normal.y * (self.radius - pen);
                *max_contact_y = Some(max_contact_y.map_or(contact_y, |m| m.max(contact_y)));
                // Walkable slope: lift vertically so forward movement climbs smoothly without backward XZ drift
                let lift = (pen / normal.y.max(0.25)).min(pen * 2.5);
                cur.y += lift;
                *grounded = true;
                if normal.y >= *best_ground_y {
                    *best_ground_y = normal.y;
                    *ground_normal = Some(normal);
                }
            } else if normal.y > 0.01 {
                // Steep non-walkable slope: push horizontally only so character cannot climb it
                let horiz = Vec3::new(push.x, 0.0, push.z);
                if horiz.length_squared() > 1e-10 {
                    *cur += horiz.normalize() * pen;
                } else {
                    *cur += push;
                }
                if wall_normal.is_none() {
                    *wall_normal = Some(normal);
                }
            } else {
                *cur += push;
                if normal.y > -0.35 && wall_normal.is_none() {
                    *wall_normal = Some(normal);
                }
            }
        };

        for _ in 0..3 {
            let prev = cur;
            for obs in world.obstacles {
                if let Some((push, normal)) =
                    Self::resolve_capsule_against_aabb(cur, self.radius, half_height, obs)
                {
                    apply_push(
                        &mut cur,
                        push,
                        normal,
                        &mut grounded,
                        &mut ground_normal,
                        &mut wall_normal,
                        &mut best_ground_y,
                        &mut max_contact_y,
                    );
                }
            }
            for mesh in world.trimeshes {
                let (sa, sb) = self.capsule_segment_at(cur, half_height);
                let (push, opt_n) = mesh.resolve_capsule(sa, sb, self.radius);
                if let Some(normal) = opt_n {
                    apply_push(
                        &mut cur,
                        push,
                        normal,
                        &mut grounded,
                        &mut ground_normal,
                        &mut wall_normal,
                        &mut best_ground_y,
                        &mut max_contact_y,
                    );
                }
            }
            for hull in world.hulls {
                let (sa, sb) = self.capsule_segment_at(cur, half_height);
                if let Some((push, normal)) = hull.resolve_capsule(sa, sb, self.radius) {
                    apply_push(
                        &mut cur,
                        push,
                        normal,
                        &mut grounded,
                        &mut ground_normal,
                        &mut wall_normal,
                        &mut best_ground_y,
                        &mut max_contact_y,
                    );
                }
            }
            if let Some(fy) = world.floor_y {
                if cur.y - half_height <= fy {
                    max_contact_y = Some(max_contact_y.map_or(fy, |m| m.max(fy)));
                    cur.y = fy + half_height;
                    grounded = true;
                    if 1.0 >= best_ground_y {
                        best_ground_y = 1.0;
                        ground_normal = Some(Vec3::Y);
                    }
                }
            }
            if (cur - prev).length_squared() < 1e-10 {
                break;
            }
        }
        (cur, ground_normal, wall_normal, grounded, max_contact_y)
    }

    fn has_capsule_overlap(
        &self,
        center: Vec3,
        radius: f32,
        half_height: f32,
        world: &CharacterCollisionWorld<'_>,
    ) -> bool {
        let half_seg = (half_height - radius).max(0.0);
        let sa = center - Vec3::Y * half_seg;
        let sb = center + Vec3::Y * half_seg;
        for obs in world.obstacles {
            if let Some((push, _)) = Self::resolve_capsule_against_aabb(center, radius, half_height, obs) {
                if push.length_squared() > 1e-6 {
                    return true;
                }
            }
        }
        for mesh in world.trimeshes {
            let (push, _) = mesh.resolve_capsule(sa, sb, radius);
            if push.length_squared() > 1e-6 {
                return true;
            }
        }
        for hull in world.hulls {
            if let Some((push, _)) = hull.resolve_capsule(sa, sb, radius) {
                if push.length_squared() > 1e-6 {
                    return true;
                }
            }
        }
        false
    }

    fn probe_down_surface(
        &self,
        center: Vec3,
        max_drop: f32,
        world: &CharacterCollisionWorld<'_>,
        min_cos: f32,
        min_normal_y: f32,
    ) -> Option<(Vec3, Vec3, f32)> {
        let steps = 12usize;
        let step = max_drop / steps as f32;
        for s in 1..=steps {
            let probe = center - Vec3::Y * (step * s as f32);
            let (resolved, opt_gn, opt_wn, hit_ground, max_contact_y) =
                self.resolve_world_capsule_with_contact(probe, self.half_height, world, min_cos);
            if hit_ground {
                let n = opt_gn.unwrap_or(Vec3::Y);
                if n.y >= min_cos {
                    let contact_y = max_contact_y.unwrap_or(resolved.y - self.half_height);
                    return Some((resolved, n, contact_y));
                }
            } else if let Some(n) = opt_wn {
                if n.y >= min_normal_y && resolved.y > probe.y {
                    let contact_y = max_contact_y.unwrap_or(resolved.y - self.half_height);
                    return Some((resolved, n, contact_y));
                }
            }
        }
        None
    }

    fn find_walkable_tread_under_footprint(
        &self,
        adv_res: Vec3,
        horiz_move: Vec3,
        wall_normal: Option<Vec3>,
        prev_feet_y: f32,
        world: &CharacterCollisionWorld<'_>,
        min_cos: f32,
    ) -> Option<(f32, Vec3, Vec3)> {
        let horiz_dir = Vec3::new(horiz_move.x, 0.0, horiz_move.z).try_normalize()?;
        let perp = Vec3::new(-horiz_dir.z, 0.0, horiz_dir.x);
        let inward = wall_normal
            .map(|n| Vec3::new(-n.x, 0.0, -n.z))
            .unwrap_or(Vec3::ZERO)
            .normalize_or_zero();

        let mut offsets = Vec::with_capacity(14);
        offsets.extend_from_slice(&[
            Vec3::ZERO,
            horiz_dir * (self.radius * 0.35),
            horiz_dir * (self.radius * 0.65),
            horiz_dir * (self.radius * 1.0),
            horiz_dir * (self.radius * 0.70) + perp * (self.radius * 0.45),
            horiz_dir * (self.radius * 0.70) - perp * (self.radius * 0.45),
            (horiz_dir * 0.35 + perp * 0.92).normalize_or_zero() * self.radius,
            (horiz_dir * 0.35 - perp * 0.92).normalize_or_zero() * self.radius,
            perp * (self.radius * 0.95),
            -perp * (self.radius * 0.95),
        ]);
        if inward.length_squared() > 1e-6 {
            offsets.extend_from_slice(&[
                inward * (self.radius * 0.65),
                inward * (self.radius * 1.0),
                (inward + horiz_dir * 0.35).normalize_or_zero() * self.radius,
                inward * (self.radius * 1.0) + horiz_dir * (self.radius * 0.25),
            ]);
        }

        let max_dist = self.half_height + self.step_height + 0.04;
        let max_tread_y = prev_feet_y + self.step_height + 1e-3;
        let mut best: Option<(f32, Vec3, Vec3)> = None;
        for off in offsets {
            let origin = Vec3::new(adv_res.x + off.x, adv_res.y, adv_res.z + off.z);
            if let Some((dist, hit_pt, hit_n)) =
                self.raycast_world(origin, Vec3::NEG_Y, max_dist, world)
            {
                if dist > 1e-4
                    && hit_n.y >= min_cos
                    && hit_pt.y > prev_feet_y + 1e-4
                    && hit_pt.y <= max_tread_y
                    && best.is_none_or(|(by, _, _)| hit_pt.y > by)
                {
                    best = Some((hit_pt.y, hit_n, hit_pt));
                }
            }
        }
        best
    }

    fn raycast_world(
        &self,
        origin: Vec3,
        dir: Vec3,
        max_dist: f32,
        world: &CharacterCollisionWorld<'_>,
    ) -> Option<(f32, Vec3, Vec3)> {
        let rd = dir.try_normalize()?;
        let mut best_t = max_dist;
        let mut best: Option<(f32, Vec3, Vec3)> = None;

        for obs in world.obstacles {
            let mut tmin = 0.0f32;
            let mut tmax = best_t;
            let mut hit_n = Vec3::Y;
            let mut missed = false;
            for axis in 0..3 {
                let o = origin[axis];
                let d = rd[axis];
                if d.abs() < 1e-7 {
                    if o < obs.min[axis] || o > obs.max[axis] {
                        missed = true;
                        break;
                    }
                } else {
                    let inv = 1.0 / d;
                    let mut t1 = (obs.min[axis] - o) * inv;
                    let mut t2 = (obs.max[axis] - o) * inv;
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
                        missed = true;
                        break;
                    }
                }
            }
            if !missed && tmin >= 0.0 && tmin <= best_t {
                best_t = tmin;
                best = Some((tmin, origin + rd * tmin, hit_n));
            }
        }
        for mesh in world.trimeshes {
            if let Some(hit) = mesh.raycast(origin, rd, best_t) {
                if hit.distance <= best_t {
                    best_t = hit.distance;
                    best = Some((hit.distance, hit.point, hit.normal));
                }
            }
        }
        for hull in world.hulls {
            if let Some((t, n)) = hull.raycast(origin, rd, best_t) {
                if t <= best_t {
                    best_t = t;
                    best = Some((t, origin + rd * t, n));
                }
            }
        }
        if let Some(fy) = world.floor_y {
            if rd.y < -1e-6 {
                let t = (fy - origin.y) / rd.y;
                if t >= 0.0 && t <= best_t {
                    best = Some((t, origin + rd * t, Vec3::Y));
                }
            }
        }
        best
    }

    pub fn move_and_slide(
        &mut self,
        desired_move: Vec3,
        dt: f32,
        obstacles: &[ObstacleAabb],
        platform_vel: Vec3,
    ) -> Vec3 {
        let world = CharacterCollisionWorld {
            obstacles,
            trimeshes: &[],
            hulls: &[],
            floor_y: self.floor_y_limit,
        };
        self.move_and_slide_world(desired_move, dt, &world, platform_vel)
    }

    /// Sub-stepped swept-capsule 3D move-and-slide against obstacles, triangle-mesh BVHs, and convex hulls.
    pub fn move_and_slide_world(
        &mut self,
        desired_move: Vec3,
        dt: f32,
        world: &CharacterCollisionWorld<'_>,
        platform_vel: Vec3,
    ) -> Vec3 {
        let start = self.pos;
        let was_grounded = self.grounded;
        let carry = if was_grounded {
            platform_vel * dt
        } else {
            Vec3::ZERO
        };
        let total_move = desired_move + carry;
        let min_cos = self.max_slope_deg.to_radians().cos();

        let max_step = (self.radius * 0.45).max(0.05);
        let substeps = ((total_move.length() / max_step).ceil() as usize).clamp(1, 24);
        let mut slide_delta = total_move / substeps as f32;

        let mut cur = self.pos;
        self.grounded = false;
        let mut ever_grounded = was_grounded;
        let mut last_ground_normal = Vec3::Y;

        for _ in 0..substeps {
            let prev = cur;
            let mut substep_grounded = false;
            let cand = cur + slide_delta;
            let (resolved, opt_gn, opt_wn, hit_ground) =
                self.resolve_world_capsule(cand, self.half_height, world, min_cos);

            if hit_ground {
                substep_grounded = true;
                ever_grounded = true;
                if let Some(n) = opt_gn {
                    last_ground_normal = n;
                }
            }

            let horiz_move = Vec3::new(slide_delta.x, 0.0, slide_delta.z);
            let is_wall_block = opt_wn.is_some();

            if is_wall_block && horiz_move.length_squared() > 1e-8 && self.step_height > 0.0 {
                // Attempt stair step-up: check headroom, lift, advance horizontally, snap down
                let prev_feet_y = prev.y - self.half_height;
                let lifted_probe = prev + Vec3::Y * self.step_height;
                let headroom_blocked = self.has_capsule_overlap(
                    lifted_probe,
                    self.radius * 0.92,
                    self.half_height * 0.98,
                    world,
                );
                if !headroom_blocked {
                    let adv = lifted_probe + horiz_move;
                    let (adv_res, _, _, _) =
                        self.resolve_world_capsule(adv, self.half_height, world, min_cos);
                    let horiz_dir = horiz_move.normalize_or_zero();
                    let step_prog =
                        Vec3::new(adv_res.x - prev.x, 0.0, adv_res.z - prev.z).dot(horiz_dir);
                    let normal_prog =
                        Vec3::new(resolved.x - prev.x, 0.0, resolved.z - prev.z).dot(horiz_dir);
                    if step_prog > normal_prog + 1e-6 && step_prog > 1e-6 {
                        let max_step_feet_y = prev_feet_y + self.step_height + 1e-3;
                        if let Some((landed, land_n, _contact_y)) = self
                            .probe_down_surface(
                                adv_res,
                                self.step_height + 0.04,
                                world,
                                min_cos,
                                min_cos,
                            )
                            .filter(|(l, _, cy)| {
                                l.y > prev.y + 1e-4
                                    && l.y - self.half_height <= max_step_feet_y
                                    && *cy <= max_step_feet_y
                            })
                        {
                            cur = landed;
                            self.grounded = true;
                            ever_grounded = true;
                            last_ground_normal = land_n;
                            continue;
                        }
                        if let Some((tread_y, tread_n, tread_pt)) = self
                            .find_walkable_tread_under_footprint(
                                adv_res,
                                horiz_move,
                                opt_wn,
                                prev_feet_y,
                                world,
                                min_cos,
                            )
                        {
                            let mut cand_land =
                                Vec3::new(adv_res.x, tread_y + self.half_height, adv_res.z);
                            let to_tread =
                                Vec3::new(tread_pt.x - adv_res.x, 0.0, tread_pt.z - adv_res.z);
                            if to_tread.length_squared() > 1e-6 {
                                let max_nudge = self.radius * 0.50;
                                let nudge = if to_tread.length() > max_nudge {
                                    to_tread.normalize() * max_nudge
                                } else {
                                    to_tread
                                };
                                let nudged = cand_land + nudge;
                                if !self.has_capsule_overlap(
                                    nudged,
                                    self.radius * 0.95,
                                    self.half_height * 0.98,
                                    world,
                                ) {
                                    cand_land = nudged;
                                }
                            }
                            if cand_land.y - self.half_height <= max_step_feet_y
                                && !self.has_capsule_overlap(
                                    cand_land,
                                    self.radius * 0.95,
                                    self.half_height * 0.98,
                                    world,
                                )
                            {
                                cur = cand_land;
                                self.grounded = true;
                                ever_grounded = true;
                                last_ground_normal = tread_n;
                                continue;
                            }
                        }
                    }
                }
            }

            cur = resolved;
            self.grounded = substep_grounded;
            if let Some(n) = opt_wn {
                let vn = slide_delta.dot(n);
                if vn < 0.0 {
                    slide_delta -= n * vn;
                }
                // Prevent climbing steep slopes above max_slope_deg
                if n.y > 0.01 && slide_delta.y > 0.0 {
                    slide_delta.y = 0.0;
                }
            }
        }

        // Step-down / ground snap if grounded at start or during substeps and moving downward or level
        if ever_grounded && !self.grounded && desired_move.y <= 0.0 {
            let max_drop = self.step_down_height.max(self.ground_snap);
            if let Some((snapped, snap_n, _)) =
                self.probe_down_surface(cur, max_drop, world, min_cos, min_cos)
            {
                let horiz_req = Vec3::new(desired_move.x, 0.0, desired_move.z);
                let snap_horiz = Vec3::new(snapped.x - cur.x, 0.0, snapped.z - cur.z);
                if horiz_req.length_squared() <= 1e-8 || snap_horiz.dot(horiz_req) >= -1e-4 {
                    cur = snapped;
                    self.grounded = true;
                    last_ground_normal = snap_n;
                }
            }
        }

        if self.grounded {
            self.ground_normal = last_ground_normal;
        } else {
            self.ground_normal = Vec3::Y;
        }
        self.pos = cur;
        self.pos - start
    }

    /// Toggle crouch with headroom verification before standing back up.
    /// Returns `true` if the requested stance transition succeeded.
    pub fn set_crouch(&mut self, crouch: bool, world: &CharacterCollisionWorld<'_>) -> bool {
        if crouch {
            if self.crouching {
                return true;
            }
            let delta = (self.standing_half_height - self.crouch_half_height).max(0.0);
            self.half_height = self.crouch_half_height;
            if self.grounded {
                self.pos.y -= delta;
            }
            self.crouching = true;
            self.stance = CharacterStance::Crouching;
            true
        } else {
            if !self.crouching {
                return true;
            }
            let delta = (self.standing_half_height - self.crouch_half_height).max(0.0);
            let cand_pos = self.pos + Vec3::Y * delta;
            let crouch_top = self.pos.y + self.crouch_half_height;
            let standing_top = cand_pos.y + self.standing_half_height;
            // Probe upper standing headroom (top aligned exactly with standing_top)
            let head_probe_hh = (delta * 0.5 + 0.05).max(self.radius);
            let head_probe_center = Vec3::new(
                cand_pos.x,
                standing_top - head_probe_hh,
                cand_pos.z,
            );
            if self.has_capsule_overlap(head_probe_center, self.radius * 0.92, head_probe_hh, world)
            {
                return false;
            }
            // Close any unprobed gap between crouch_top and the bottom of the upper probe
            let upper_probe_bottom = standing_top - 2.0 * head_probe_hh;
            if upper_probe_bottom > crouch_top + 1e-4 {
                let gap = upper_probe_bottom - crouch_top;
                let lower_hh = (gap * 0.5 + 0.02).max(self.radius);
                let lower_center_y = (crouch_top + lower_hh).min(standing_top - lower_hh);
                let lower_center = Vec3::new(cand_pos.x, lower_center_y, cand_pos.z);
                if self.has_capsule_overlap(lower_center, self.radius * 0.92, lower_hh, world) {
                    return false;
                }
            }
            self.pos = cand_pos;
            self.half_height = self.standing_half_height;
            self.crouching = false;
            self.stance = CharacterStance::Standing;
            true
        }
    }

    /// Attempt a forward mantle onto a reachable ledge or vault over a thin obstacle.
    pub fn try_mantle_or_vault(
        &mut self,
        forward: Vec3,
        world: &CharacterCollisionWorld<'_>,
    ) -> Option<ParkourAction> {
        let fwd = Vec3::new(forward.x, 0.0, forward.z).try_normalize()?;
        let feet = self.feet_y();
        let probe_dist = self.radius + 0.95;

        // Find wall face in front at chest height
        let mut wall_hit: Option<(f32, Vec3, Vec3)> = None;
        for h in [0.55, 0.95, 1.3] {
            if let Some((d, pt, n)) =
                self.raycast_world(Vec3::new(self.pos.x, feet + h, self.pos.z), fwd, probe_dist, world)
            {
                if n.y.abs() < 0.5 {
                    wall_hit = Some((d, pt, n));
                    break;
                }
            }
        }
        let (_, wall_pt, ledge_normal) = wall_hit?;

        // Probe downward onto the ledge top just behind the wall face
        let top_probe_xz = wall_pt + fwd * (self.radius + 0.12);
        let top_start = Vec3::new(top_probe_xz.x, feet + self.mantle_max_height + 0.35, top_probe_xz.z);
        let (_, top_pt, top_n) = self.raycast_world(top_start, Vec3::NEG_Y, self.mantle_max_height + 0.4, world)?;
        let min_cos = self.max_slope_deg.to_radians().cos();
        if top_n.y < min_cos {
            return None;
        }
        let ledge_h = top_pt.y - feet;
        if ledge_h < self.step_height * 0.8 || ledge_h > self.mantle_max_height {
            return None;
        }

        let apex_pos = Vec3::new(
            top_pt.x,
            top_pt.y + self.standing_half_height + 0.02,
            top_pt.z,
        );
        if self.has_capsule_overlap(apex_pos, self.radius * 0.9, self.standing_half_height * 0.95, world)
        {
            return None;
        }

        // Check if obstacle is thin enough to vault completely over
        let far_xz = wall_pt + fwd * (self.vault_max_depth + self.radius);
        let far_start = Vec3::new(far_xz.x, top_pt.y + self.standing_half_height, far_xz.z);
        if let Some((_, far_pt, far_n)) = self.raycast_world(far_start, Vec3::NEG_Y, self.mantle_max_height + 1.5, world) {
            if far_n.y >= min_cos && far_pt.y < top_pt.y - 0.35 {
                let end_pos = Vec3::new(
                    far_pt.x,
                    far_pt.y + self.standing_half_height + 0.02,
                    far_pt.z,
                );
                if !self.has_capsule_overlap(end_pos, self.radius * 0.9, self.standing_half_height * 0.95, world) {
                    let action = ParkourAction {
                        kind: CharacterStance::Vaulting,
                        start_pos: self.pos,
                        apex_pos,
                        end_pos,
                        ledge_normal,
                    };
                    self.pos = end_pos;
                    self.half_height = self.standing_half_height;
                    self.crouching = false;
                    self.stance = CharacterStance::Vaulting;
                    self.grounded = true;
                    return Some(action);
                }
            }
        }

        let action = ParkourAction {
            kind: CharacterStance::Mantling,
            start_pos: self.pos,
            apex_pos: apex_pos + Vec3::Y * 0.1,
            end_pos: apex_pos,
            ledge_normal,
        };
        self.pos = apex_pos;
        self.half_height = self.standing_half_height;
        self.crouching = false;
        self.stance = CharacterStance::Mantling;
        self.grounded = true;
        Some(action)
    }

    /// Detect nearby cover in `forward` direction and populate `CoverInfo` + `CharacterStance::InCover`.
    pub fn detect_cover(
        &mut self,
        forward: Vec3,
        world: &CharacterCollisionWorld<'_>,
    ) -> Option<CoverInfo> {
        let fwd = match Vec3::new(forward.x, 0.0, forward.z).try_normalize() {
            Some(f) => f,
            None => {
                self.cover = None;
                return None;
            }
        };
        let feet = self.feet_y();
        let probe_dist = self.radius + 0.95;
        let waist_origin = Vec3::new(self.pos.x, feet + 0.75, self.pos.z);

        let Some((_, wall_pt, wall_normal)) = self.raycast_world(waist_origin, fwd, probe_dist, world) else {
            self.cover = None;
            if self.stance == CharacterStance::InCover {
                self.stance = if self.crouching {
                    CharacterStance::Crouching
                } else {
                    CharacterStance::Standing
                };
            }
            return None;
        };
        if wall_normal.y.abs() >= 0.5 {
            self.cover = None;
            return None;
        }

        let eye_origin = Vec3::new(self.pos.x, feet + 1.55, self.pos.z);
        let eye_hit = self.raycast_world(eye_origin, fwd, probe_dist + 0.15, world);
        let can_peek_over = eye_hit.is_none();

        // Measure cover top height
        let top_xz = wall_pt + fwd * 0.12;
        let cover_height = self
            .raycast_world(Vec3::new(top_xz.x, feet + 2.4, top_xz.z), Vec3::NEG_Y, 2.5, world)
            .map(|(_, pt, _)| (pt.y - feet).max(0.5))
            .unwrap_or(if can_peek_over { 1.1 } else { 2.0 });

        let right = fwd.cross(Vec3::Y).normalize_or_zero();
        let side_offset = self.radius + 0.55;
        let can_peek_left = self
            .raycast_world(waist_origin - right * side_offset, fwd, probe_dist + 0.25, world)
            .is_none();
        let can_peek_right = self
            .raycast_world(waist_origin + right * side_offset, fwd, probe_dist + 0.25, world)
            .is_none();

        let info = CoverInfo {
            wall_normal,
            cover_height,
            is_low_cover: can_peek_over,
            can_peek_over,
            can_peek_left,
            can_peek_right,
        };
        self.cover = Some(info);
        self.stance = CharacterStance::InCover;
        Some(info)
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

// ============================================================================
// 8. Skeleton-Driven RagdollRig
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RagdollMode {
    Kinematic,
    BlendingToRagdoll { alpha: f32 },
    Active,
    Recovering { elapsed: f32, duration: f32 },
}

#[derive(Clone, Copy, Debug)]
pub struct RagdollBoneBinding {
    pub joint_index: usize,
    pub parent_joint: Option<usize>,
    pub body_index: usize,
    pub rest_length: f32,
    pub capsule_radius: f32,
    pub rest_dir_local: Vec3,
}

#[derive(Clone, Debug)]
pub struct RagdollRig {
    pub solver: JointSolver,
    pub bindings: Vec<RagdollBoneBinding>,
    pub mode: RagdollMode,
    pub floor_y: f32,
    pub damping: f32,
    pub blend_speed: f32,
    pub rest_poses: Vec<JointPose>,
}

fn ragdoll_bone_mass_and_radius(name: &str, depth: usize) -> (f32, f32) {
    let lower = name.to_ascii_lowercase();
    if lower.contains("pelvis") || lower.contains("hips") || lower.contains("root") {
        (16.0, 0.14)
    } else if lower.contains("spine") || lower.contains("chest") || lower.contains("torso") {
        (12.0, 0.13)
    } else if lower.contains("head") || lower.contains("neck") {
        (5.5, 0.11)
    } else if lower.contains("thigh") || lower.contains("upper_leg") || lower.contains("calf") {
        (6.0, 0.085)
    } else if lower.contains("hand") || lower.contains("foot") {
        (2.0, 0.06)
    } else {
        let m = (8.0 / (depth as f32 + 1.0)).clamp(2.0, 12.0);
        (m, 0.075)
    }
}

fn compute_skeleton_world_mats(skeleton: &Skeleton, local_poses: &[JointPose]) -> Vec<Mat4> {
    let n = skeleton.joints.len();
    let locals: Vec<Mat4> = (0..n)
        .map(|i| local_poses.get(i).map_or(Mat4::IDENTITY, |p| p.to_mat4()))
        .collect();
    let mut world: Vec<Option<Mat4>> = vec![None; n];
    let mut stack: Vec<usize> = Vec::with_capacity(16);
    for start in 0..n {
        if world[start].is_some() {
            continue;
        }
        stack.clear();
        let mut cur = start;
        while world[cur].is_none() {
            stack.push(cur);
            match skeleton.joints[cur].parent {
                Some(p) if p < n && !stack.contains(&p) => cur = p,
                _ => break,
            }
        }
        while let Some(idx) = stack.pop() {
            let w = match skeleton.joints[idx].parent {
                Some(p) if p < n => world[p].unwrap_or(Mat4::IDENTITY) * locals[idx],
                _ => locals[idx],
            };
            world[idx] = Some(w);
        }
    }
    world.into_iter().map(|m| m.unwrap_or(Mat4::IDENTITY)).collect()
}

impl RagdollRig {
    pub fn from_skeleton(skeleton: &Skeleton, initial_poses: &[JointPose], root_xform: Mat4) -> Self {
        let mut solver = JointSolver::new(Vec3::new(0.0, -9.81, 0.0));
        let world_mats = compute_skeleton_world_mats(skeleton, initial_poses);
        let n = skeleton.joints.len();
        let mut bindings = Vec::with_capacity(n);

        for (i, jm) in world_mats.iter().enumerate().take(n) {
            let mut depth = 0usize;
            let mut p = skeleton.joints[i].parent;
            while let Some(pi) = p {
                depth += 1;
                if depth > n {
                    break;
                }
                p = skeleton.joints.get(pi).and_then(|j| j.parent);
            }
            let (mass, cap_r) = ragdoll_bone_mass_and_radius(&skeleton.joints[i].name, depth);
            let wpos = root_xform.transform_point3(jm.w_axis.truncate());
            let body_index = solver.add_body(wpos, mass);
            let rest_dir_local = initial_poses
                .get(i)
                .map(|jp| jp.translation.normalize_or_zero())
                .unwrap_or(Vec3::ZERO);

            bindings.push(RagdollBoneBinding {
                joint_index: i,
                parent_joint: skeleton.joints[i].parent,
                body_index,
                rest_length: 0.0,
                capsule_radius: cap_r,
                rest_dir_local,
            });
        }

        for i in 0..n {
            if let Some(parent) = bindings[i].parent_joint {
                if parent < n {
                    let pa = solver.bodies[bindings[parent].body_index].pos;
                    let pb = solver.bodies[bindings[i].body_index].pos;
                    let rest_len = (pb - pa).length().max(0.04);
                    bindings[i].rest_length = rest_len;
                    solver.add_joint(JointConstraint {
                        body_a: bindings[parent].body_index,
                        body_b: bindings[i].body_index,
                        anchor_a: Vec3::ZERO,
                        anchor_b: Vec3::ZERO,
                        kind: JointKind::Distance { rest_len },
                    });
                }
            }
        }

        Self {
            solver,
            bindings,
            mode: RagdollMode::Kinematic,
            floor_y: 0.0,
            damping: 2.2,
            blend_speed: 5.0,
            rest_poses: initial_poses.to_vec(),
        }
    }

    pub fn activate_from_pose(
        &mut self,
        skeleton: &Skeleton,
        poses: &[JointPose],
        root_xform: Mat4,
        inherited_vel: Vec3,
    ) {
        let world_mats = compute_skeleton_world_mats(skeleton, poses);
        for b in &self.bindings {
            if let (Some(wm), Some(body)) = (
                world_mats.get(b.joint_index),
                self.solver.bodies.get_mut(b.body_index),
            ) {
                body.pos = root_xform.transform_point3(wm.w_axis.truncate());
                body.vel = inherited_vel;
            }
        }
        self.mode = RagdollMode::Active;
    }

    pub fn start_blend_to_ragdoll(
        &mut self,
        skeleton: &Skeleton,
        poses: &[JointPose],
        root_xform: Mat4,
        initial_alpha: f32,
    ) {
        let world_mats = compute_skeleton_world_mats(skeleton, poses);
        for b in &self.bindings {
            if let (Some(wm), Some(body)) = (
                world_mats.get(b.joint_index),
                self.solver.bodies.get_mut(b.body_index),
            ) {
                body.pos = root_xform.transform_point3(wm.w_axis.truncate());
                body.vel = Vec3::ZERO;
            }
        }
        self.mode = RagdollMode::BlendingToRagdoll {
            alpha: initial_alpha.clamp(0.0, 1.0),
        };
    }

    pub fn start_recovery(&mut self, duration_s: f32) {
        self.mode = RagdollMode::Recovering {
            elapsed: 0.0,
            duration: duration_s.max(0.05),
        };
    }

    pub fn apply_bone_impulse(&mut self, joint_index: usize, impulse: Vec3) {
        if let Some(binding) = self.bindings.iter().find(|b| b.joint_index == joint_index) {
            if let Some(body) = self.solver.bodies.get_mut(binding.body_index) {
                body.vel += impulse * body.inv_mass;
                if matches!(self.mode, RagdollMode::Kinematic) {
                    self.mode = RagdollMode::Active;
                }
            }
        }
    }

    pub fn step(
        &mut self,
        dt: f32,
        iterations: u32,
        trimeshes: &[&TriMeshCollider],
        obstacles: &[ObstacleAabb],
    ) {
        if dt <= 0.0 {
            return;
        }
        match self.mode {
            RagdollMode::Kinematic => return,
            RagdollMode::BlendingToRagdoll { alpha } => {
                let next = (alpha + self.blend_speed * dt).min(1.0);
                self.mode = if next >= 1.0 - 1e-4 {
                    RagdollMode::Active
                } else {
                    RagdollMode::BlendingToRagdoll { alpha: next }
                };
            }
            RagdollMode::Recovering { elapsed, duration } => {
                let next = elapsed + dt;
                if next >= duration {
                    self.mode = RagdollMode::Kinematic;
                    return;
                }
                self.mode = RagdollMode::Recovering {
                    elapsed: next,
                    duration,
                };
            }
            RagdollMode::Active => {}
        }

        self.solver.step(dt, iterations.max(4));
        let damp = (1.0 - self.damping * dt).clamp(0.0, 1.0);

        for binding in &self.bindings {
            let r = binding.capsule_radius;
            let Some(body) = self.solver.bodies.get_mut(binding.body_index) else {
                continue;
            };
            body.vel *= damp;

            if body.pos.y - r < self.floor_y {
                body.pos.y = self.floor_y + r;
                if body.vel.y < 0.0 {
                    body.vel.y = -body.vel.y * 0.1;
                }
                body.vel.x *= 0.8;
                body.vel.z *= 0.8;
            }

            for obs in obstacles {
                let closest = body.pos.clamp(obs.min, obs.max);
                let delta = body.pos - closest;
                let d2 = delta.length_squared();
                if d2 < r * r {
                    let d = d2.sqrt();
                    let n = if d > 1e-6 { delta / d } else { Vec3::Y };
                    body.pos += n * (r - d);
                    let vn = body.vel.dot(n);
                    if vn < 0.0 {
                        body.vel -= n * vn * 1.1;
                    }
                }
            }

            for mesh in trimeshes {
                let push = mesh.resolve_sphere(body.pos, r);
                if push.length_squared() > 1e-10 {
                    body.pos += push;
                    let n = push.normalize_or_zero();
                    let vn = body.vel.dot(n);
                    if vn < 0.0 {
                        body.vel -= n * vn * 1.1;
                    }
                }
            }
        }
    }

    /// Write simulated bone positions back into `poses` rotations/root translation,
    /// respecting `RagdollMode` blend weights.
    pub fn write_to_poses(
        &self,
        skeleton: &Skeleton,
        poses: &mut [JointPose],
        root_xform: Mat4,
    ) {
        let weight = match self.mode {
            RagdollMode::Kinematic => return,
            RagdollMode::BlendingToRagdoll { alpha } => alpha.clamp(0.0, 1.0),
            RagdollMode::Active => 1.0,
            RagdollMode::Recovering { elapsed, duration } => {
                (1.0 - elapsed / duration.max(1e-4)).clamp(0.0, 1.0)
            }
        };
        if weight <= 1e-5 || poses.len() < skeleton.joints.len() {
            return;
        }

        let n = skeleton.joints.len();
        let inv_root = root_xform.inverse();
        let anim_poses = poses.to_vec();

        // Compute topological order (parents before children)
        let mut order = Vec::with_capacity(n);
        let mut visited = vec![false; n];
        fn visit(idx: usize, skeleton: &Skeleton, visited: &mut [bool], order: &mut Vec<usize>) {
            if visited[idx] {
                return;
            }
            visited[idx] = true;
            if let Some(p) = skeleton.joints[idx].parent {
                if p < skeleton.joints.len() {
                    visit(p, skeleton, visited, order);
                }
            }
            order.push(idx);
        }
        for i in 0..n {
            visit(i, skeleton, &mut visited, &mut order);
        }

        // First child per joint for bone-segment aiming
        let mut first_child: Vec<Option<usize>> = vec![None; n];
        for i in 0..n {
            if let Some(p) = skeleton.joints[i].parent {
                if p < n && first_child[p].is_none() {
                    first_child[p] = Some(i);
                }
            }
        }

        let mut solved_world_rot: Vec<Quat> = vec![Quat::IDENTITY; n];
        let (_, root_rot, _) = root_xform.to_scale_rotation_translation();

        for &j in &order {
            let parent_w_rot = match skeleton.joints[j].parent {
                Some(p) if p < n => solved_world_rot[p],
                _ => root_rot,
            };

            if skeleton.joints[j].parent.is_none() {
                if let Some(b) = self.bindings.get(j) {
                    if let Some(body) = self.solver.bodies.get(b.body_index) {
                        let local_root_pos = inv_root.transform_point3(body.pos);
                        poses[j].translation = anim_poses[j].translation.lerp(local_root_pos, weight);
                    }
                }
            }

            if let Some(c) = first_child[j] {
                if let (Some(bj), Some(bc)) = (self.bindings.get(j), self.bindings.get(c)) {
                    let pos_j = self.solver.bodies[bj.body_index].pos;
                    let pos_c = self.solver.bodies[bc.body_index].pos;
                    let target_dir_world = (pos_c - pos_j).normalize_or_zero();
                    let local_child_dir = anim_poses[c].translation.normalize_or_zero();
                    if target_dir_world.length_squared() > 0.5
                        && local_child_dir.length_squared() > 0.5
                    {
                        let target_in_parent =
                            (parent_w_rot.inverse() * target_dir_world).normalize_or_zero();
                        let cur_in_parent =
                            (anim_poses[j].rotation.normalize() * local_child_dir).normalize_or_zero();
                        if target_in_parent.length_squared() > 0.5
                            && cur_in_parent.length_squared() > 0.5
                        {
                            let delta = Quat::from_rotation_arc(cur_in_parent, target_in_parent);
                            let ragdoll_rot = (delta * anim_poses[j].rotation).normalize();
                            poses[j].rotation =
                                anim_poses[j].rotation.normalize().slerp(ragdoll_rot, weight);
                        }
                    }
                }
            }
            solved_world_rot[j] = (parent_w_rot * poses[j].rotation).normalize();
        }
    }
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
        // 1. Distance pendulum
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

        // 2. Standalone Hinge (zero anchors) stays bounded at rest radius & respects angle limits
        let mut hinge_solver = JointSolver::new(Vec3::new(0.0, -9.81, 0.0));
        let ha = hinge_solver.add_body(Vec3::new(0.0, 5.0, 0.0), 0.0);
        let hb = hinge_solver.add_body(Vec3::new(1.0, 5.0, 0.0), 1.0);
        hinge_solver.add_joint(JointConstraint {
            body_a: ha,
            body_b: hb,
            anchor_a: Vec3::ZERO,
            anchor_b: Vec3::ZERO,
            kind: JointKind::Hinge {
                axis: Vec3::Z,
                min_angle: -0.5,
                max_angle: 0.5,
            },
        });
        for _ in 0..60 {
            hinge_solver.step(1.0 / 60.0, 8);
        }
        let rel = hinge_solver.bodies[hb].pos - hinge_solver.bodies[ha].pos;
        let len = rel.length();
        assert!(rel.is_finite(), "standalone hinge produced non-finite position");
        assert!(
            (len - 1.0).abs() < 0.05 && len <= 1.2,
            "standalone hinge radius exploded: rel={rel:?}, len={len}"
        );
        assert!(rel.z.abs() < 1e-4, "hinge drifted out of plane: rel={rel:?}");
        let angle = rel.y.atan2(rel.x);
        assert!(
            (-0.5 - 1e-3..=0.5 + 1e-3).contains(&angle),
            "hinge exceeded [-0.5, 0.5]: angle={angle}, rel={rel:?}"
        );

        // 3. Anchored Distance (rest_len=0) + Hinge maintains anchor coincidence
        let mut anchored = JointSolver::new(Vec3::new(0.0, -9.81, 0.0));
        let aa = anchored.add_body(Vec3::new(0.0, 5.0, 0.0), 0.0);
        let ab = anchored.add_body(Vec3::new(1.0, 5.0, 0.0), 1.0);
        let anchor_a = Vec3::new(0.5, 0.0, 0.0);
        let anchor_b = Vec3::new(-0.5, 0.0, 0.0);
        anchored.add_joint(JointConstraint {
            body_a: aa,
            body_b: ab,
            anchor_a,
            anchor_b,
            kind: JointKind::Distance { rest_len: 0.0 },
        });
        anchored.add_joint(JointConstraint {
            body_a: aa,
            body_b: ab,
            anchor_a,
            anchor_b,
            kind: JointKind::Hinge {
                axis: Vec3::Z,
                min_angle: -0.5,
                max_angle: 0.5,
            },
        });
        for _ in 0..60 {
            anchored.step(1.0 / 60.0, 8);
        }
        let pa = anchored.bodies[aa].pos + anchor_a;
        let pb = anchored.bodies[ab].pos + anchor_b;
        let anchor_err = (pb - pa).length();
        assert!(
            anchor_err <= 0.05,
            "anchored Distance+Hinge tore anchors apart: err={anchor_err}, pa={pa:?}, pb={pb:?}"
        );

        // 4. Direct push to `joints` + non-zero initial limit violation does not explode velocity
        let mut pushed = JointSolver::new(Vec3::new(0.0, -9.81, 0.0));
        let pa_idx = pushed.add_body(Vec3::new(0.0, 5.0, 0.0), 0.0);
        let pb_idx = pushed.add_body(Vec3::new(1.0, 5.0, 0.0), 1.0);
        pushed.joints.push(JointConstraint {
            body_a: pa_idx,
            body_b: pb_idx,
            anchor_a: Vec3::ZERO,
            anchor_b: Vec3::ZERO,
            kind: JointKind::Hinge {
                axis: Vec3::Z,
                min_angle: 0.2,
                max_angle: 0.8,
            },
        });
        for _ in 0..60 {
            pushed.step(1.0 / 60.0, 8);
        }
        let prel = pushed.bodies[pb_idx].pos - pushed.bodies[pa_idx].pos;
        let pangle = prel.y.atan2(prel.x);
        assert!(
            (prel.length() - 1.0).abs() < 0.05 && (0.2 - 1e-3..=0.8 + 1e-3).contains(&pangle),
            "direct-push hinge failed: rel={prel:?}, angle={pangle}"
        );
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

    #[test]
    fn trimesh_capsule_resolve_and_sweep_detect_ramp() {
        // 30-degree ramp rising along +X
        let slope = 30.0f32.to_radians();
        let ramp_top_y = 6.0 * slope.tan();
        let tris = vec![
            [
                Vec3::new(0.0, 0.0, -3.0),
                Vec3::new(6.0, ramp_top_y, -3.0),
                Vec3::new(6.0, ramp_top_y, 3.0),
            ],
            [
                Vec3::new(0.0, 0.0, -3.0),
                Vec3::new(6.0, ramp_top_y, 3.0),
                Vec3::new(0.0, 0.0, 3.0),
            ],
        ];
        let mesh = TriMeshCollider::new(tris);
        let sweep = mesh
            .sweep_capsule(
                Vec3::new(2.0, 2.5, 0.0),
                Vec3::new(2.0, 3.5, 0.0),
                Vec3::new(0.0, -3.0, 0.0),
                0.35,
            )
            .expect("sweep should hit ramp");
        assert!(sweep.0 > 0.0 && sweep.0 < 1.0);
        assert!(sweep.2.y > 0.8);

        let hull = ConvexHullCollider::from_box(Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 1.0));
        let (push, n) = hull
            .resolve_capsule(Vec3::new(1.15, 0.5, 0.0), Vec3::new(1.15, 1.5, 0.0), 0.35)
            .expect("capsule overlaps hull");
        assert!(push.x > 0.15 && n.x > 0.9, "push={push:?} n={n:?}");
    }

    #[test]
    fn character_controller_slopes_stairs_crouch_parkour_and_cover() {
        // Walk up a 28-deg TriMesh ramp
        let slope = 28.0f32.to_radians();
        let ramp_h = 6.0 * slope.tan();
        let floor_and_ramp = TriMeshCollider::new(vec![
            [Vec3::new(-4.0, 0.0, -3.0), Vec3::new(0.0, 0.0, 3.0), Vec3::new(-4.0, 0.0, 3.0)],
            [Vec3::new(-4.0, 0.0, -3.0), Vec3::new(0.0, 0.0, -3.0), Vec3::new(0.0, 0.0, 3.0)],
            [Vec3::new(0.0, 0.0, -3.0), Vec3::new(6.0, ramp_h, 3.0), Vec3::new(0.0, 0.0, 3.0)],
            [Vec3::new(0.0, 0.0, -3.0), Vec3::new(6.0, ramp_h, -3.0), Vec3::new(6.0, ramp_h, 3.0)],
        ]);
        let world = CharacterCollisionWorld {
            obstacles: &[],
            trimeshes: &[&floor_and_ramp],
            hulls: &[],
            floor_y: None,
        };
        let mut cc = CharacterController::new(Vec3::new(-1.0, 0.9, 0.0));
        for _ in 0..35 {
            cc.move_and_slide_world(Vec3::new(0.12, -0.04, 0.0), 1.0 / 60.0, &world, Vec3::ZERO);
        }
        assert!(cc.grounded, "character should stay grounded on ramp");
        assert!(cc.feet_y() > 1.2, "character should climb ramp: feet_y={}", cc.feet_y());
        assert!(cc.ground_normal.y > 0.8 && cc.ground_normal.y < 0.95);

        // Crouch + blocked headroom prevents uncrouching
        let low_ceiling = ObstacleAabb {
            min: Vec3::new(-2.0, 1.25, -2.0),
            max: Vec3::new(2.0, 2.5, 2.0),
        };
        let crouch_world = CharacterCollisionWorld {
            obstacles: &[low_ceiling],
            trimeshes: &[],
            hulls: &[],
            floor_y: Some(0.0),
        };
        let mut crouch_cc = CharacterController::new(Vec3::new(-3.0, 0.9, 0.0));
        crouch_cc.grounded = true;
        assert!(crouch_cc.set_crouch(true, &crouch_world));
        crouch_cc.pos.x = 0.0;
        assert!(!crouch_cc.set_crouch(false, &crouch_world), "low ceiling must block stand-up");
        assert!(crouch_cc.crouching);

        // Mantle onto chest-high ledge & Vault over thin waist wall
        let ledge = ObstacleAabb {
            min: Vec3::new(1.0, 0.0, -2.0),
            max: Vec3::new(4.0, 1.35, 2.0),
        };
        let mantle_world = CharacterCollisionWorld {
            obstacles: &[ledge],
            trimeshes: &[],
            hulls: &[],
            floor_y: Some(0.0),
        };
        let mut parkour_cc = CharacterController::new(Vec3::new(0.45, 0.9, 0.0));
        let m_act = parkour_cc
            .try_mantle_or_vault(Vec3::X, &mantle_world)
            .expect("should mantle onto 1.35m ledge");
        assert_eq!(m_act.kind, CharacterStance::Mantling);
        assert!(parkour_cc.feet_y() >= 1.3);

        let thin_wall = ObstacleAabb {
            min: Vec3::new(1.0, 0.0, -1.0),
            max: Vec3::new(1.5, 1.05, 1.0),
        };
        let vault_world = CharacterCollisionWorld {
            obstacles: &[thin_wall],
            trimeshes: &[],
            hulls: &[],
            floor_y: Some(0.0),
        };
        let mut vault_cc = CharacterController::new(Vec3::new(0.45, 0.9, 0.0));
        let v_act = vault_cc
            .try_mantle_or_vault(Vec3::X, &vault_world)
            .expect("should vault over thin wall");
        assert_eq!(v_act.kind, CharacterStance::Vaulting);
        assert!(vault_cc.pos.x > 1.5);

        // Cover detection (low cover with peek over + peek left/right)
        let mut cover_cc = CharacterController::new(Vec3::new(0.45, 0.9, 0.0));
        let cov = cover_cc
            .detect_cover(Vec3::X, &vault_world)
            .expect("should detect low cover wall");
        assert!(cov.is_low_cover);
        assert!(cov.can_peek_over);
        assert_eq!(cover_cc.stance, CharacterStance::InCover);
    }

    #[test]
    fn ragdoll_rig_falls_reacts_to_impulse_and_recovers() {
        use crate::animation::Joint;
        let skeleton = Skeleton {
            joints: vec![
                Joint {
                    name: "pelvis".into(),
                    parent: None,
                    rest_translation: Vec3::new(0.0, 1.5, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "spine".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(0.0, 0.45, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "head".into(),
                    parent: Some(1),
                    rest_translation: Vec3::new(0.0, 0.35, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
            ],
            inverse_bind_matrices: vec![Mat4::IDENTITY; 3],
        };
        let mut poses = skeleton.rest_poses();
        let mut rig = RagdollRig::from_skeleton(&skeleton, &poses, Mat4::IDENTITY);
        rig.activate_from_pose(&skeleton, &poses, Mat4::IDENTITY, Vec3::ZERO);
        rig.apply_bone_impulse(2, Vec3::new(30.0, 0.0, 0.0));
        for _ in 0..45 {
            rig.step(1.0 / 60.0, 8, &[], &[]);
        }
        rig.write_to_poses(&skeleton, &mut poses, Mat4::IDENTITY);
        assert!(rig.solver.bodies[2].pos.x > 0.2, "head should deflect from impulse");
        assert!(rig.solver.bodies.iter().all(|b| b.pos.y >= -0.05));
        assert!(poses[0].rotation.angle_between(Quat::IDENTITY) > 0.05);

        rig.start_recovery(0.5);
        for _ in 0..35 {
            rig.step(1.0 / 60.0, 6, &[], &[]);
        }
        assert_eq!(rig.mode, RagdollMode::Kinematic);
    }

    #[test]
    fn character_controller_multi_substep_step_down_and_deep_drop() {
        // Fast move (desired_move.x = 0.6 -> substeps > 1) off a 0.3m ledge must snap down to lower floor
        let ledge = ObstacleAabb {
            min: Vec3::new(-2.0, 0.0, -2.0),
            max: Vec3::new(0.2, 0.3, 2.0),
        };
        let world = CharacterCollisionWorld {
            obstacles: &[ledge],
            trimeshes: &[],
            hulls: &[],
            floor_y: Some(0.0),
        };
        let mut cc = CharacterController::new(Vec3::new(0.0, 1.2, 0.0));
        cc.grounded = true;
        cc.move_and_slide_world(Vec3::new(0.6, 0.0, 0.0), 1.0 / 60.0, &world, Vec3::ZERO);
        assert!(cc.grounded, "must snap onto lower floor after fast ledge exit");
        assert!(
            cc.feet_y().abs() < 1e-3,
            "expected feet_y ~= 0.0, got {}",
            cc.feet_y()
        );

        // Over a deep 2.0m drop (no floor within step_down_height), must leave grounded == false
        let high_ledge = ObstacleAabb {
            min: Vec3::new(-2.0, 1.0, -2.0),
            max: Vec3::new(0.2, 2.0, 2.0),
        };
        let deep_world = CharacterCollisionWorld {
            obstacles: &[high_ledge],
            trimeshes: &[],
            hulls: &[],
            floor_y: Some(0.0),
        };
        let mut cc_deep = CharacterController::new(Vec3::new(0.0, 2.9, 0.0));
        cc_deep.grounded = true;
        cc_deep.move_and_slide_world(Vec3::new(0.6, 0.0, 0.0), 1.0 / 60.0, &deep_world, Vec3::ZERO);
        assert!(!cc_deep.grounded, "deep drop must clear grounded flag");
        assert!(cc_deep.feet_y() > 1.5);
    }

    #[test]
    fn character_controller_walks_up_trimesh_and_aabb_stairs_and_blocks_steep_cliff() {
        let quad = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| [[a, b, c], [a, c, d]];

        // 1. TriMeshCollider 3-step staircase (0.25m rise, 0.6m tread per step)
        let mut stair_tris = Vec::new();
        stair_tris.extend(quad(
            Vec3::new(-3.0, 0.0, -2.0),
            Vec3::new(0.0, 0.0, -2.0),
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(-3.0, 0.0, 2.0),
        ));
        for i in 0..3 {
            let x0 = i as f32 * 0.6;
            let x1 = if i == 2 { 3.5 } else { x0 + 0.6 };
            let y0 = i as f32 * 0.25;
            let y1 = y0 + 0.25;
            // Riser
            stair_tris.extend(quad(
                Vec3::new(x0, y0, -2.0),
                Vec3::new(x0, y1, -2.0),
                Vec3::new(x0, y1, 2.0),
                Vec3::new(x0, y0, 2.0),
            ));
            // Tread
            stair_tris.extend(quad(
                Vec3::new(x0, y1, -2.0),
                Vec3::new(x1, y1, -2.0),
                Vec3::new(x1, y1, 2.0),
                Vec3::new(x0, y1, 2.0),
            ));
        }
        let stair_mesh = TriMeshCollider::new(stair_tris);
        let tm_world = CharacterCollisionWorld {
            obstacles: &[],
            trimeshes: &[&stair_mesh],
            hulls: &[],
            floor_y: Some(0.0),
        };
        let mut cc_tm = CharacterController::new(Vec3::new(-1.0, 0.9, 0.0));
        for _ in 0..45 {
            cc_tm.move_and_slide_world(Vec3::new(0.08, -0.05, 0.0), 1.0 / 60.0, &tm_world, Vec3::ZERO);
        }
        assert!(
            cc_tm.feet_y() >= 0.70 && cc_tm.pos.x > 1.2,
            "TriMesh stairs at 0.08 m/frame failed: pos={:?}, feet_y={}",
            cc_tm.pos,
            cc_tm.feet_y()
        );

        // 2. ObstacleAabb staircase at 0.08 m/frame
        let aabb_stairs = [
            ObstacleAabb {
                min: Vec3::new(0.0, 0.0, -2.0),
                max: Vec3::new(0.6, 0.25, 2.0),
            },
            ObstacleAabb {
                min: Vec3::new(0.6, 0.0, -2.0),
                max: Vec3::new(3.5, 0.50, 2.0),
            },
        ];
        let aabb_world = CharacterCollisionWorld {
            obstacles: &aabb_stairs,
            trimeshes: &[],
            hulls: &[],
            floor_y: Some(0.0),
        };
        let mut cc_aabb = CharacterController::new(Vec3::new(-1.0, 0.9, 0.0));
        for _ in 0..40 {
            cc_aabb.move_and_slide_world(Vec3::new(0.08, -0.05, 0.0), 1.0 / 60.0, &aabb_world, Vec3::ZERO);
        }
        assert!(
            cc_aabb.feet_y() >= 0.45 && cc_aabb.pos.x > 0.6,
            "ObstacleAabb stairs at 0.08 m/frame failed: pos={:?}, feet_y={}",
            cc_aabb.pos,
            cc_aabb.feet_y()
        );

        // 3. Steep 68-degree tall TriMeshCollider cliff must still block climbing
        let cliff_top_x = 4.0 / 68.0f32.to_radians().tan();
        let mut cliff_tris = Vec::new();
        cliff_tris.extend(quad(
            Vec3::new(-3.0, 0.0, -2.0),
            Vec3::new(0.0, 0.0, -2.0),
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(-3.0, 0.0, 2.0),
        ));
        cliff_tris.extend(quad(
            Vec3::new(0.0, 0.0, -2.0),
            Vec3::new(cliff_top_x, 4.0, -2.0),
            Vec3::new(cliff_top_x, 4.0, 2.0),
            Vec3::new(0.0, 0.0, 2.0),
        ));
        let cliff_mesh = TriMeshCollider::new(cliff_tris);
        let cliff_world = CharacterCollisionWorld {
            obstacles: &[],
            trimeshes: &[&cliff_mesh],
            hulls: &[],
            floor_y: Some(0.0),
        };
        let mut cc_cliff = CharacterController::new(Vec3::new(-1.0, 0.9, 0.0));
        for _ in 0..40 {
            cc_cliff.move_and_slide_world(Vec3::new(0.08, -0.05, 0.0), 1.0 / 60.0, &cliff_world, Vec3::ZERO);
        }
        assert!(
            cc_cliff.feet_y() < 0.05 && cc_cliff.pos.x < 0.0,
            "68-deg cliff must block climbing: pos={:?}, feet_y={}",
            cc_cliff.pos,
            cc_cliff.feet_y()
        );

        // 4. Ultra-slow 0.01 m/frame crouch-walk climbs TriMesh stairs cleanly
        let mut cc_slow = CharacterController::new(Vec3::new(-0.5, 0.9, 0.0));
        cc_slow.grounded = true;
        assert!(cc_slow.set_crouch(true, &tm_world));
        for _ in 0..320 {
            cc_slow.move_and_slide_world(Vec3::new(0.01, -0.05, 0.0), 1.0 / 60.0, &tm_world, Vec3::ZERO);
        }
        assert!(
            cc_slow.feet_y() >= 0.70 && cc_slow.pos.x > 1.2,
            "ultra-slow 0.01 m/frame crouch stair climb failed: pos={:?}, feet_y={}",
            cc_slow.pos,
            cc_slow.feet_y()
        );

        // 5. Diagonal (37-deg crouched, 45-deg & 60-deg standing) climbs on wide 3-step TriMesh & ObstacleAabb stairs
        let mut wide_stair_tris = Vec::new();
        wide_stair_tris.extend(quad(
            Vec3::new(-3.0, 0.0, -5.0),
            Vec3::new(0.0, 0.0, -5.0),
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(-3.0, 0.0, 5.0),
        ));
        for i in 0..3 {
            let x0 = i as f32 * 0.6;
            let x1 = if i == 2 { 6.0 } else { x0 + 0.6 };
            let y0 = i as f32 * 0.25;
            let y1 = y0 + 0.25;
            wide_stair_tris.extend(quad(
                Vec3::new(x0, y0, -5.0),
                Vec3::new(x0, y1, -5.0),
                Vec3::new(x0, y1, 5.0),
                Vec3::new(x0, y0, 5.0),
            ));
            wide_stair_tris.extend(quad(
                Vec3::new(x0, y1, -5.0),
                Vec3::new(x1, y1, -5.0),
                Vec3::new(x1, y1, 5.0),
                Vec3::new(x0, y1, 5.0),
            ));
        }
        let wide_stair_mesh = TriMeshCollider::new(wide_stair_tris);
        let wide_tm_world = CharacterCollisionWorld {
            obstacles: &[],
            trimeshes: &[&wide_stair_mesh],
            hulls: &[],
            floor_y: Some(0.0),
        };
        let wide_aabb_stairs = [
            ObstacleAabb {
                min: Vec3::new(0.0, 0.0, -5.0),
                max: Vec3::new(0.6, 0.25, 5.0),
            },
            ObstacleAabb {
                min: Vec3::new(0.6, 0.0, -5.0),
                max: Vec3::new(1.2, 0.50, 5.0),
            },
            ObstacleAabb {
                min: Vec3::new(1.2, 0.0, -5.0),
                max: Vec3::new(6.0, 0.75, 5.0),
            },
        ];
        let wide_aabb_world = CharacterCollisionWorld {
            obstacles: &wide_aabb_stairs,
            trimeshes: &[],
            hulls: &[],
            floor_y: Some(0.0),
        };

        // 5a. Standing 45-deg diagonal (0.03, -0.05, 0.03) x 120 on TriMesh & ObstacleAabb
        let mut cc45_tm = CharacterController::new(Vec3::new(-0.5, 0.9, -1.0));
        cc45_tm.grounded = true;
        for _ in 0..120 {
            cc45_tm.move_and_slide_world(Vec3::new(0.03, -0.05, 0.03), 1.0 / 60.0, &wide_tm_world, Vec3::ZERO);
        }
        assert!(
            cc45_tm.feet_y() >= 0.74 && cc45_tm.pos.x > 1.2,
            "standing 45-deg TriMesh diagonal stair climb failed: pos={:?}, feet_y={}",
            cc45_tm.pos,
            cc45_tm.feet_y()
        );

        let mut cc45_aabb = CharacterController::new(Vec3::new(-0.5, 0.9, -1.0));
        cc45_aabb.grounded = true;
        for _ in 0..120 {
            cc45_aabb.move_and_slide_world(Vec3::new(0.03, -0.05, 0.03), 1.0 / 60.0, &wide_aabb_world, Vec3::ZERO);
        }
        assert!(
            cc45_aabb.feet_y() >= 0.74 && cc45_aabb.pos.x > 1.2,
            "standing 45-deg ObstacleAabb diagonal stair climb failed: pos={:?}, feet_y={}",
            cc45_aabb.pos,
            cc45_aabb.feet_y()
        );

        // 5b. Standing 60-deg diagonal (0.02, -0.05, 0.035) x 150 on TriMesh & ObstacleAabb
        let mut cc60_tm = CharacterController::new(Vec3::new(-0.5, 0.9, -1.5));
        cc60_tm.grounded = true;
        for _ in 0..150 {
            cc60_tm.move_and_slide_world(Vec3::new(0.02, -0.05, 0.035), 1.0 / 60.0, &wide_tm_world, Vec3::ZERO);
        }
        assert!(
            cc60_tm.feet_y() >= 0.74 && cc60_tm.pos.x > 1.2,
            "standing 60-deg TriMesh diagonal stair climb failed: pos={:?}, feet_y={}",
            cc60_tm.pos,
            cc60_tm.feet_y()
        );

        let mut cc60_aabb = CharacterController::new(Vec3::new(-0.5, 0.9, -1.5));
        cc60_aabb.grounded = true;
        for _ in 0..150 {
            cc60_aabb.move_and_slide_world(Vec3::new(0.02, -0.05, 0.035), 1.0 / 60.0, &wide_aabb_world, Vec3::ZERO);
        }
        assert!(
            cc60_aabb.feet_y() >= 0.74 && cc60_aabb.pos.x > 1.2,
            "standing 60-deg ObstacleAabb diagonal stair climb failed: pos={:?}, feet_y={}",
            cc60_aabb.pos,
            cc60_aabb.feet_y()
        );

        // 5c. Crouched 0.01 m/frame diagonal (0.008, -0.05, 0.006) x 420 on TriMesh
        let mut cc37_crouch = CharacterController::new(Vec3::new(-0.5, 0.9, -0.5));
        cc37_crouch.grounded = true;
        assert!(cc37_crouch.set_crouch(true, &wide_tm_world));
        for _ in 0..420 {
            cc37_crouch.move_and_slide_world(Vec3::new(0.008, -0.05, 0.006), 1.0 / 60.0, &wide_tm_world, Vec3::ZERO);
        }
        assert!(
            cc37_crouch.feet_y() >= 0.74 && cc37_crouch.pos.x > 1.2,
            "crouched 37-deg diagonal TriMesh stair climb failed: pos={:?}, feet_y={}",
            cc37_crouch.pos,
            cc37_crouch.feet_y()
        );

        // 6. Tall 0.50m block (> step_height 0.45m) remains blocked even on diagonal approach
        let tall_block = ObstacleAabb {
            min: Vec3::new(0.0, 0.0, -5.0),
            max: Vec3::new(2.0, 0.50, 5.0),
        };
        let tall_world = CharacterCollisionWorld {
            obstacles: &[tall_block],
            trimeshes: &[],
            hulls: &[],
            floor_y: Some(0.0),
        };
        let mut cc_tall = CharacterController::new(Vec3::new(-0.5, 0.9, -1.0));
        cc_tall.grounded = true;
        for _ in 0..60 {
            cc_tall.move_and_slide_world(Vec3::new(0.03, -0.05, 0.03), 1.0 / 60.0, &tall_world, Vec3::ZERO);
        }
        assert!(
            cc_tall.feet_y() < 0.05 && cc_tall.pos.x < 0.0,
            "0.50m block must reject diagonal step-up: pos={:?}, feet_y={}",
            cc_tall.pos,
            cc_tall.feet_y()
        );

        let make_box_trimesh = |x0: f32, x1: f32, y1: f32, z0: f32, z1: f32| {
            let mut tris = Vec::new();
            // Front face (-X)
            tris.extend(quad(
                Vec3::new(x0, 0.0, z0),
                Vec3::new(x0, y1, z0),
                Vec3::new(x0, y1, z1),
                Vec3::new(x0, 0.0, z1),
            ));
            // Back face (+X)
            tris.extend(quad(
                Vec3::new(x1, 0.0, z1),
                Vec3::new(x1, y1, z1),
                Vec3::new(x1, y1, z0),
                Vec3::new(x1, 0.0, z0),
            ));
            // Top face (+Y)
            tris.extend(quad(
                Vec3::new(x0, y1, z0),
                Vec3::new(x1, y1, z0),
                Vec3::new(x1, y1, z1),
                Vec3::new(x0, y1, z1),
            ));
            TriMeshCollider::new(tris)
        };

        // 7. 0.25 m/frame sprint and 0.15 m/frame walk stay blocked by 0.50m, 0.55m, and 0.46m barriers
        //    (ObstacleAabb & TriMeshCollider, both 0.30m narrow and 2.0m wide)
        for &(height, width) in &[(0.50f32, 0.30f32), (0.50, 2.0), (0.55, 0.30), (0.55, 2.0), (0.46, 0.30), (0.46, 2.0)] {
            let obs = ObstacleAabb {
                min: Vec3::new(0.0, 0.0, -5.0),
                max: Vec3::new(width, height, 5.0),
            };
            let obs_world = CharacterCollisionWorld {
                obstacles: &[obs],
                trimeshes: &[],
                hulls: &[],
                floor_y: Some(0.0),
            };
            let tm = make_box_trimesh(0.0, width, height, -5.0, 5.0);
            let tm_b_world = CharacterCollisionWorld {
                obstacles: &[],
                trimeshes: &[&tm],
                hulls: &[],
                floor_y: Some(0.0),
            };
            for &(label, world) in &[("aabb", &obs_world), ("trimesh", &tm_b_world)] {
                for &move_vec in &[
                    Vec3::new(0.25, -0.05, 0.0),
                    Vec3::new(0.15, -0.05, 0.0),
                    Vec3::new(0.15, 0.0, 0.0),
                ] {
                    let mut cc = CharacterController::new(Vec3::new(-0.5, 0.9, 0.0));
                    cc.grounded = true;
                    for _ in 0..30 {
                        cc.move_and_slide_world(move_vec, 1.0 / 60.0, world, Vec3::ZERO);
                    }
                    assert!(
                        cc.feet_y() < 0.05 && cc.pos.x < 0.0,
                        "{label} barrier (h={height}, w={width}) must block {move_vec:?}: pos={:?}, feet_y={}",
                        cc.pos,
                        cc.feet_y()
                    );
                }
            }
        }

        // 8. 45-deg diagonal walk (0.03, -0.05, 0.03) stays blocked by 0.30m narrow 0.46m tall barrier
        let narrow_46_obs = ObstacleAabb {
            min: Vec3::new(0.0, 0.0, -5.0),
            max: Vec3::new(0.30, 0.46, 5.0),
        };
        let narrow_46_obs_world = CharacterCollisionWorld {
            obstacles: &[narrow_46_obs],
            trimeshes: &[],
            hulls: &[],
            floor_y: Some(0.0),
        };
        let narrow_46_tm = make_box_trimesh(0.0, 0.30, 0.46, -5.0, 5.0);
        let narrow_46_tm_world = CharacterCollisionWorld {
            obstacles: &[],
            trimeshes: &[&narrow_46_tm],
            hulls: &[],
            floor_y: Some(0.0),
        };
        for &(label, world) in &[("aabb", &narrow_46_obs_world), ("trimesh", &narrow_46_tm_world)] {
            let mut cc = CharacterController::new(Vec3::new(-0.5, 0.9, -1.0));
            cc.grounded = true;
            for _ in 0..90 {
                cc.move_and_slide_world(Vec3::new(0.03, -0.05, 0.03), 1.0 / 60.0, world, Vec3::ZERO);
            }
            assert!(
                cc.feet_y() < 0.05 && cc.pos.x < 0.0,
                "{label} 0.30m narrow 0.46m barrier must block 45-deg diagonal walk: pos={:?}, feet_y={}",
                cc.pos,
                cc.feet_y()
            );
        }

        // 9. Exact step_height (0.45m) and 0.44m valid steps still climb cleanly at 0.15, 0.25, and diagonal
        for &step_h in &[0.44f32, 0.45f32] {
            let step_obs = ObstacleAabb {
                min: Vec3::new(0.0, 0.0, -5.0),
                max: Vec3::new(4.5, step_h, 5.0),
            };
            let step_obs_world = CharacterCollisionWorld {
                obstacles: &[step_obs],
                trimeshes: &[],
                hulls: &[],
                floor_y: Some(0.0),
            };
            let step_tm = make_box_trimesh(0.0, 4.5, step_h, -5.0, 5.0);
            let step_tm_world = CharacterCollisionWorld {
                obstacles: &[],
                trimeshes: &[&step_tm],
                hulls: &[],
                floor_y: Some(0.0),
            };
            for &(label, world) in &[("aabb", &step_obs_world), ("trimesh", &step_tm_world)] {
                for &(move_vec, frames) in &[
                    (Vec3::new(0.25, -0.05, 0.0), 15usize),
                    (Vec3::new(0.15, -0.05, 0.0), 25usize),
                    (Vec3::new(0.03, -0.05, 0.03), 60usize),
                ] {
                    let mut cc = CharacterController::new(Vec3::new(-0.5, 0.9, -1.0));
                    cc.grounded = true;
                    for _ in 0..frames {
                        cc.move_and_slide_world(move_vec, 1.0 / 60.0, world, Vec3::ZERO);
                    }
                    assert!(
                        (cc.feet_y() - step_h).abs() < 0.02 && cc.pos.x > 0.3,
                        "{label} valid {step_h}m step failed to climb with {move_vec:?}: pos={:?}, feet_y={}",
                        cc.pos,
                        cc.feet_y()
                    );
                }
            }
        }
    }

    #[test]
    fn character_controller_uncrouch_ceiling_clearance_alignment() {
        // 1.85m ceiling allows uncrouching (standing crown = 1.80m)
        let high_ceiling = ObstacleAabb {
            min: Vec3::new(-2.0, 1.85, -2.0),
            max: Vec3::new(2.0, 2.5, 2.0),
        };
        let high_world = CharacterCollisionWorld {
            obstacles: &[high_ceiling],
            trimeshes: &[],
            hulls: &[],
            floor_y: Some(0.0),
        };
        let mut cc = CharacterController::new(Vec3::new(0.0, 0.9, 0.0));
        cc.grounded = true;
        assert!(cc.set_crouch(true, &high_world));
        assert!(
            cc.set_crouch(false, &high_world),
            "1.85m ceiling must allow standing up (crown 1.80m)"
        );
        assert!(!cc.crouching);

        // 1.60m ceiling blocks uncrouching
        let low_ceiling = ObstacleAabb {
            min: Vec3::new(-2.0, 1.60, -2.0),
            max: Vec3::new(2.0, 2.5, 2.0),
        };
        let low_world = CharacterCollisionWorld {
            obstacles: &[low_ceiling],
            trimeshes: &[],
            hulls: &[],
            floor_y: Some(0.0),
        };
        assert!(cc.set_crouch(true, &low_world));
        assert!(
            !cc.set_crouch(false, &low_world),
            "1.60m ceiling must block standing up"
        );
        assert!(cc.crouching);

        // Thin horizontal bar at [1.06, 1.09] (inside former [1.04, 1.10] gap) blocks standing up
        let thin_bar = ObstacleAabb {
            min: Vec3::new(-2.0, 1.06, -0.05),
            max: Vec3::new(2.0, 1.09, 0.05),
        };
        let bar_world = CharacterCollisionWorld {
            obstacles: &[thin_bar],
            trimeshes: &[],
            hulls: &[],
            floor_y: Some(0.0),
        };
        assert!(
            !cc.set_crouch(false, &bar_world),
            "thin bar at [1.06, 1.09] just above crouched crown must block standing up"
        );
        assert!(cc.crouching);
    }
}
