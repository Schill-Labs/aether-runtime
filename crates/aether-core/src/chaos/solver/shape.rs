//! Collision shapes and their mass properties.

use super::math::Aabb;
use glam::{Mat3, Quat, Vec3};

/// Collision shape in the body frame. `offset` places the shape relative to the centre of
/// mass (debris chunks: the proxy box is not centred on the COM).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Sphere { radius: f32 },
    Box { half: Vec3 },
    /// Infinite half-space `dot(n, x) <= offset` in the body frame. Static bodies only.
    Plane { normal: Vec3, offset: f32 },
}

impl Shape {
    pub fn is_plane(&self) -> bool {
        matches!(self, Shape::Plane { .. })
    }

    /// Validate dimensions (finite, positive).
    pub fn validate(&self) -> Result<(), String> {
        match *self {
            Shape::Sphere { radius } if radius.is_finite() && radius > 0.0 => Ok(()),
            Shape::Box { half } if half.is_finite() && half.min_element() > 0.0 => Ok(()),
            Shape::Plane { normal, offset } if normal.is_finite() && offset.is_finite() && normal.length() > 0.5 => Ok(()),
            _ => Err(format!("invalid shape {self:?}")),
        }
    }

    /// Volume (zero for planes).
    pub fn volume(&self) -> f32 {
        match *self {
            Shape::Sphere { radius } => 4.0 / 3.0 * std::f32::consts::PI * radius * radius * radius,
            Shape::Box { half } => 8.0 * half.x * half.y * half.z,
            Shape::Plane { .. } => 0.0,
        }
    }

    /// Unit-density inertia tensor about the shape's own centre, multiplied by `mass`.
    pub fn inertia(&self, mass: f32) -> Mat3 {
        match *self {
            Shape::Sphere { radius } => Mat3::from_diagonal(Vec3::splat(0.4 * mass * radius * radius)),
            Shape::Box { half } => {
                let k = mass / 3.0;
                Mat3::from_diagonal(Vec3::new(
                    k * (half.y * half.y + half.z * half.z),
                    k * (half.x * half.x + half.z * half.z),
                    k * (half.x * half.x + half.y * half.y),
                ))
            }
            Shape::Plane { .. } => Mat3::ZERO,
        }
    }

    /// Radius of the bounding sphere about the shape centre.
    pub fn bounding_radius(&self) -> f32 {
        match *self {
            Shape::Sphere { radius } => radius,
            Shape::Box { half } => half.length(),
            Shape::Plane { .. } => f32::INFINITY,
        }
    }

    /// World AABB of the shape whose centre is at `c` with rotation `q`.
    pub fn aabb(&self, c: Vec3, q: Quat) -> Aabb {
        match *self {
            Shape::Sphere { radius } => Aabb::new(c - Vec3::splat(radius), c + Vec3::splat(radius)),
            Shape::Box { half } => {
                let m = Mat3::from_quat(q);
                let e = Vec3::new(
                    m.x_axis.x.abs() * half.x + m.y_axis.x.abs() * half.y + m.z_axis.x.abs() * half.z,
                    m.x_axis.y.abs() * half.x + m.y_axis.y.abs() * half.y + m.z_axis.y.abs() * half.z,
                    m.x_axis.z.abs() * half.x + m.y_axis.z.abs() * half.y + m.z_axis.z.abs() * half.z,
                );
                Aabb::new(c - e, c + e)
            }
            Shape::Plane { .. } => Aabb::new(Vec3::splat(-1.0e18), Vec3::splat(1.0e18)),
        }
    }
}

/// Mass, inertia about the COM (body frame) for a shape at `offset` from the COM.
pub fn mass_properties(shape: &Shape, offset: Vec3, density: f32) -> (f32, Mat3) {
    let mass = (shape.volume() * density).max(1.0e-6);
    let mut i = shape.inertia(mass);
    // The COM is defined at the body origin; an off-centre shape adds a parallel-axis term.
    let d2 = offset.length_squared();
    if d2 > 0.0 {
        i += (Mat3::IDENTITY * d2 - Mat3::from_cols(offset * offset.x, offset * offset.y, offset * offset.z)) * mass;
    }
    (mass, i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_mass_and_rotated_aabb() {
        let s = Shape::Box { half: Vec3::new(1.0, 0.5, 0.25) };
        let (m, i) = mass_properties(&s, Vec3::ZERO, 2.0);
        assert!((m - 2.0).abs() < 1.0e-5);
        assert!((i.x_axis.x - 2.0 / 3.0 * (0.25 + 0.0625)).abs() < 1.0e-5);
        let a = s.aabb(Vec3::ZERO, Quat::from_rotation_z(std::f32::consts::FRAC_PI_2));
        assert!((a.max.x - 0.5).abs() < 1.0e-5 && (a.max.y - 1.0).abs() < 1.0e-5);
        assert!(Shape::Box { half: Vec3::new(1.0, -1.0, 1.0) }.validate().is_err());
    }
}
