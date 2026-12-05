//! Small math helpers shared by the rigid solver.

use glam::{Mat3, Quat, Vec3};
use std::hash::{BuildHasherDefault, Hasher};

/// Integrate an orientation by an angular displacement `dtheta` (radians, world frame) with
/// the first-order quaternion update, renormalised.
#[inline]
pub fn rot_delta(q: Quat, dtheta: Vec3) -> Quat {
    let dq = Quat::from_xyzw(dtheta.x, dtheta.y, dtheta.z, 0.0) * q;
    Quat::from_xyzw(q.x + 0.5 * dq.x, q.y + 0.5 * dq.y, q.z + 0.5 * dq.z, q.w + 0.5 * dq.w).normalize()
}

/// Skew-symmetric cross-product matrix: `skew(a) * b == a.cross(b)`.
#[inline]
pub fn skew(a: Vec3) -> Mat3 {
    Mat3::from_cols(Vec3::new(0.0, a.z, -a.y), Vec3::new(-a.z, 0.0, a.x), Vec3::new(a.y, -a.x, 0.0))
}

/// World-space tensor `R * m * R^T` for a body rotation `q`.
#[inline]
pub fn rotate_tensor(q: Quat, m: Mat3) -> Mat3 {
    let r = Mat3::from_quat(q);
    r * m * r.transpose()
}

/// Deterministic orthonormal tangent basis for a unit normal (Duff et al. 2017).
#[inline]
pub fn tangent_basis(n: Vec3) -> (Vec3, Vec3) {
    let sign = 1.0f32.copysign(n.z);
    let a = -1.0 / (sign + n.z);
    let b = n.x * n.y * a;
    (
        Vec3::new(1.0 + sign * n.x * n.x * a, sign * b, -sign * n.x),
        Vec3::new(b, sign + n.y * n.y * a, -n.y),
    )
}

/// Implicit gyroscopic update (Catto, GDC 2015): one Newton step of the Euler equation
/// `I dw/dt + w x I w = 0` in body space. Unconditionally stable for spinning asymmetric
/// bodies, unlike the explicit `w x I w` torque which gains energy.
#[inline]
pub fn gyroscopic_step(q: Quat, w: Vec3, inertia_local: Mat3, h: f32) -> Vec3 {
    let wb = q.conjugate() * w;
    let iw = inertia_local * wb;
    let f = h * wb.cross(iw);
    let j = inertia_local + (skew(wb) * inertia_local - skew(iw)) * h;
    let det = j.determinant();
    if !det.is_finite() || det.abs() < 1.0e-20 {
        return w;
    }
    let wb2 = wb - j.inverse() * f;
    q * wb2
}

/// Axis-aligned bounding box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub const EMPTY: Aabb = Aabb { min: Vec3::splat(f32::MAX), max: Vec3::splat(f32::MIN) };

    #[inline]
    pub fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    #[inline]
    pub fn overlaps(&self, o: &Aabb) -> bool {
        self.min.x <= o.max.x
            && self.max.x >= o.min.x
            && self.min.y <= o.max.y
            && self.max.y >= o.min.y
            && self.min.z <= o.max.z
            && self.max.z >= o.min.z
    }

    #[inline]
    pub fn contains(&self, o: &Aabb) -> bool {
        self.min.x <= o.min.x
            && self.min.y <= o.min.y
            && self.min.z <= o.min.z
            && self.max.x >= o.max.x
            && self.max.y >= o.max.y
            && self.max.z >= o.max.z
    }

    #[inline]
    pub fn union(&self, o: &Aabb) -> Aabb {
        Aabb { min: self.min.min(o.min), max: self.max.max(o.max) }
    }

    #[inline]
    pub fn expand(&self, r: f32) -> Aabb {
        Aabb { min: self.min - Vec3::splat(r), max: self.max + Vec3::splat(r) }
    }

    /// Half the surface area (the SAH cost metric).
    #[inline]
    pub fn perimeter(&self) -> f32 {
        let d = self.max - self.min;
        d.x * d.y + d.y * d.z + d.z * d.x
    }

    #[inline]
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
}

/// FxHash-style hasher: deterministic (no random seed) and fast for integer keys.
#[derive(Default, Clone, Copy)]
pub struct FxHasher(u64);

impl Hasher for FxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.write_u64(i as u64);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

pub type FxBuild = BuildHasherDefault<FxHasher>;
pub type FxHashMap<K, V> = std::collections::HashMap<K, V, FxBuild>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tangent_basis_is_orthonormal() {
        for n in [Vec3::X, Vec3::Y, Vec3::Z, -Vec3::Z, Vec3::new(0.3, -0.8, 0.52).normalize()] {
            let (t1, t2) = tangent_basis(n);
            assert!((t1.length() - 1.0).abs() < 1.0e-5);
            assert!((t2.length() - 1.0).abs() < 1.0e-5);
            assert!(t1.dot(n).abs() < 1.0e-5 && t2.dot(n).abs() < 1.0e-5 && t1.dot(t2).abs() < 1.0e-5);
        }
    }

    #[test]
    fn skew_matches_cross() {
        let a = Vec3::new(1.0, -2.0, 0.5);
        let b = Vec3::new(0.3, 0.7, -1.1);
        assert!((skew(a) * b - a.cross(b)).length() < 1.0e-6);
    }
}
