//! Point-vs-world collision shared by cloth and soft bodies: planes analytically, every other
//! world shape through parry point projection, plus analytic character colliders.

use crate::physics_parry::{ParryBody, ParryColliderKind};
use glam::Vec3;

#[derive(Clone, Copy, Debug)]
pub enum WorldCol {
    Plane { n: Vec3, off: f32 },
    Shape { body: u32, min: Vec3, max: Vec3 },
}

#[inline]
fn pcv(v: Vec3) -> parry3d::math::Vector {
    parry3d::math::Vector::new(v.x, v.y, v.z)
}

#[inline]
fn from_pv(v: parry3d::math::Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// Collect solid world colliders whose bounds overlap `[lo - pad, hi + pad]`.
pub fn gather(world: &[ParryBody], lo: Vec3, hi: Vec3, pad: f32, out: &mut Vec<WorldCol>) {
    out.clear();
    let (lo, hi) = (lo - Vec3::splat(pad), hi + Vec3::splat(pad));
    for (i, b) in world.iter().enumerate() {
        if !b.solid {
            continue;
        }
        match &b.kind {
            ParryColliderKind::Plane { normal, offset } => {
                out.push(WorldCol::Plane { n: Vec3::from_array(*normal), off: *offset });
            }
            _ => {
                let pose = parry3d::math::Pose::translation(b.position[0], b.position[1], b.position[2]);
                let aabb = b.shape.compute_aabb(&pose);
                let (mn, mx) = (from_pv(aabb.mins), from_pv(aabb.maxs));
                if mx.x < lo.x || mn.x > hi.x || mx.y < lo.y || mn.y > hi.y || mx.z < lo.z || mn.z > hi.z {
                    continue;
                }
                out.push(WorldCol::Shape {
                    body: i as u32,
                    min: mn - Vec3::splat(pad),
                    max: mx + Vec3::splat(pad),
                });
            }
        }
    }
}

/// Contact of a point of radius `r` with one collider: `(normal out of the solid, depth)`.
pub fn contact(col: &WorldCol, world: &[ParryBody], p: Vec3, r: f32) -> Option<(Vec3, f32)> {
    match col {
        WorldCol::Plane { n, off } => {
            let d = off - n.dot(p) + r;
            if d <= 0.0 {
                None
            } else {
                Some((*n, d))
            }
        }
        WorldCol::Shape { body, min, max } => {
            if p.x < min.x || p.x > max.x || p.y < min.y || p.y > max.y || p.z < min.z || p.z > max.z {
                return None;
            }
            let wb = &world[*body as usize];
            let pose = parry3d::math::Pose::translation(wb.position[0], wb.position[1], wb.position[2]);
            let proj = wb.shape.project_point(&pose, pcv(p), false);
            let q = from_pv(proj.point);
            if proj.is_inside {
                let nn = (q - p).normalize_or_zero();
                if nn == Vec3::ZERO {
                    return None;
                }
                Some((nn, (q - p).length() + r))
            } else {
                let diff = p - q;
                let dist = diff.length();
                if dist >= r || dist < 1.0e-9 {
                    None
                } else {
                    Some((diff / dist, r - dist))
                }
            }
        }
    }
}

/// Coulomb friction on the slip `p - prev` along a contact of the given normal and depth.
#[inline]
pub fn friction(p: Vec3, prev: Vec3, n: Vec3, depth: f32, mu: f32) -> Vec3 {
    let slip = p - prev;
    let tang = slip - n * slip.dot(n);
    let tl = tang.length();
    if tl < 1.0e-9 {
        return p;
    }
    p - tang / tl * tl.min(mu * depth)
}
