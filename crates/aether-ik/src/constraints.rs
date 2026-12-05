//! Biomechanical joint rotational constraints in local rest space.
//!
//! All limits are formulated in quaternion swing-twist space relative to a joint's
//! rest orientation, eliminating Euler gimbal lock and matching production AAA
//! rigs (Unreal Control Rig, Maya, O3DE).

use crate::error::{codes, IkError, IkResult};
use crate::math::{
    any_orthogonal, sanitize_f32, sanitize_quat, signed_twist_angle, swing_twist_decomposition,
    EPS_LEN_SQ,
};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

/// Rotational constraint applied to a joint's local rotation relative to its rest rotation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum JointConstraint {
    /// Unconstrained 3-DoF rotation.
    #[default]
    None,
    /// 1-DoF hinge (e.g. knee, elbow, finger phalanx) rotating purely around `axis`
    /// in local rest space, clamped to `[min_angle_rad, max_angle_rad]`.
    Hinge {
        axis: Vec3,
        min_angle_rad: f32,
        max_angle_rad: f32,
    },
    /// Symmetric spherical cone + twist limit around `twist_axis` in local rest space.
    Cone {
        twist_axis: Vec3,
        max_swing_rad: f32,
        min_twist_rad: f32,
        max_twist_rad: f32,
    },
    /// Elliptical cone + twist limit (e.g. spine, neck, shoulder, hip where pitch and
    /// yaw ranges differ).
    EllipticalCone {
        /// Primary bone/aim axis along which twist is measured.
        twist_axis: Vec3,
        /// Reference axis orthogonal to `twist_axis` defining the "up" (yaw-rotation) axis.
        swing_up_axis: Vec3,
        /// Maximum swing angle around `swing_up_axis` (yaw-like swing) in radians.
        max_swing_up_rad: f32,
        /// Maximum swing angle around `twist_axis x swing_up_axis` (pitch-like swing) in radians.
        max_swing_side_rad: f32,
        /// Minimum twist angle around `twist_axis` in radians.
        min_twist_rad: f32,
        /// Maximum twist angle around `twist_axis` in radians.
        max_twist_rad: f32,
    },
}

impl JointConstraint {
    /// Construct a hinge constraint with degree bounds.
    pub fn hinge_deg(axis: Vec3, min_deg: f32, max_deg: f32) -> Self {
        Self::Hinge {
            axis: axis.try_normalize().unwrap_or(Vec3::X),
            min_angle_rad: min_deg.to_radians(),
            max_angle_rad: max_deg.to_radians(),
        }
    }

    /// Construct a symmetric cone + twist constraint with degree bounds.
    pub fn cone_deg(
        twist_axis: Vec3,
        max_swing_deg: f32,
        min_twist_deg: f32,
        max_twist_deg: f32,
    ) -> Self {
        Self::Cone {
            twist_axis: twist_axis.try_normalize().unwrap_or(Vec3::Y),
            max_swing_rad: max_swing_deg.to_radians(),
            min_twist_rad: min_twist_deg.to_radians(),
            max_twist_rad: max_twist_deg.to_radians(),
        }
    }

    /// Construct an elliptical cone + twist constraint with degree bounds.
    pub fn elliptical_cone_deg(
        twist_axis: Vec3,
        swing_up_axis: Vec3,
        max_swing_up_deg: f32,
        max_swing_side_deg: f32,
        min_twist_deg: f32,
        max_twist_deg: f32,
    ) -> Self {
        Self::EllipticalCone {
            twist_axis: twist_axis.try_normalize().unwrap_or(Vec3::Z),
            swing_up_axis: swing_up_axis.try_normalize().unwrap_or(Vec3::Y),
            max_swing_up_rad: max_swing_up_deg.to_radians(),
            max_swing_side_rad: max_swing_side_deg.to_radians(),
            min_twist_rad: min_twist_deg.to_radians(),
            max_twist_rad: max_twist_deg.to_radians(),
        }
    }

    /// Validate constraint parameters and return a structured `AE-IKL-0008` error if invalid.
    pub fn validate(&self) -> IkResult<()> {
        match *self {
            Self::None => Ok(()),
            Self::Hinge {
                axis,
                min_angle_rad,
                max_angle_rad,
            } => {
                if !axis.is_finite() || axis.length_squared() <= EPS_LEN_SQ {
                    return Err(IkError::error(
                        codes::INVALID_CONSTRAINT,
                        "hinge constraint axis must be finite and non-zero",
                    ));
                }
                if !min_angle_rad.is_finite()
                    || !max_angle_rad.is_finite()
                    || min_angle_rad > max_angle_rad
                {
                    return Err(IkError::error(
                        codes::INVALID_CONSTRAINT,
                        format!(
                            "hinge bounds [{min_angle_rad}, {max_angle_rad}] are non-finite or inverted"
                        ),
                    ));
                }
                Ok(())
            }
            Self::Cone {
                twist_axis,
                max_swing_rad,
                min_twist_rad,
                max_twist_rad,
            } => {
                if !twist_axis.is_finite() || twist_axis.length_squared() <= EPS_LEN_SQ {
                    return Err(IkError::error(
                        codes::INVALID_CONSTRAINT,
                        "cone constraint twist_axis must be finite and non-zero",
                    ));
                }
                if !max_swing_rad.is_finite() || !(0.0..=PI).contains(&max_swing_rad) {
                    return Err(IkError::error(
                        codes::INVALID_CONSTRAINT,
                        format!("cone max_swing_rad ({max_swing_rad}) must be in [0, PI]"),
                    ));
                }
                if !min_twist_rad.is_finite()
                    || !max_twist_rad.is_finite()
                    || min_twist_rad > max_twist_rad
                {
                    return Err(IkError::error(
                        codes::INVALID_CONSTRAINT,
                        format!("cone twist bounds [{min_twist_rad}, {max_twist_rad}] are invalid"),
                    ));
                }
                Ok(())
            }
            Self::EllipticalCone {
                twist_axis,
                swing_up_axis,
                max_swing_up_rad,
                max_swing_side_rad,
                min_twist_rad,
                max_twist_rad,
            } => {
                if !twist_axis.is_finite() || twist_axis.length_squared() <= EPS_LEN_SQ {
                    return Err(IkError::error(
                        codes::INVALID_CONSTRAINT,
                        "elliptical cone twist_axis must be finite and non-zero",
                    ));
                }
                if !swing_up_axis.is_finite() || swing_up_axis.length_squared() <= EPS_LEN_SQ {
                    return Err(IkError::error(
                        codes::INVALID_CONSTRAINT,
                        "elliptical cone swing_up_axis must be finite and non-zero",
                    ));
                }
                let ta = twist_axis.normalize();
                let su = swing_up_axis.normalize();
                if (su - ta * su.dot(ta)).length_squared() <= EPS_LEN_SQ {
                    return Err(IkError::error(
                        codes::INVALID_CONSTRAINT,
                        "elliptical cone swing_up_axis must not be collinear with twist_axis",
                    ));
                }
                if !max_swing_up_rad.is_finite()
                    || !(0.0..=PI).contains(&max_swing_up_rad)
                    || !max_swing_side_rad.is_finite()
                    || !(0.0..=PI).contains(&max_swing_side_rad)
                {
                    return Err(IkError::error(
                        codes::INVALID_CONSTRAINT,
                        "elliptical cone swing limits must be in [0, PI]",
                    ));
                }
                if !min_twist_rad.is_finite()
                    || !max_twist_rad.is_finite()
                    || min_twist_rad > max_twist_rad
                {
                    return Err(IkError::error(
                        codes::INVALID_CONSTRAINT,
                        "elliptical cone twist bounds are invalid",
                    ));
                }
                Ok(())
            }
        }
    }

    /// Clamp a joint's local rotation `local_rot` relative to `rest_rot`.
    /// Returns `(clamped_local_rot, was_clamped)`.
    pub fn clamp(&self, rest_rot: Quat, local_rot: Quat) -> (Quat, bool) {
        let rest = sanitize_quat(rest_rot);
        let local = sanitize_quat(local_rot);
        let delta = sanitize_quat(rest.conjugate() * local);

        match *self {
            Self::None => (local, false),
            Self::Hinge {
                axis,
                min_angle_rad,
                max_angle_rad,
            } => {
                let Some(ax) = axis.try_normalize() else {
                    return (local, false);
                };
                let (swing, twist) = swing_twist_decomposition(delta, ax);
                let angle = signed_twist_angle(twist, ax);
                let lo = sanitize_f32(min_angle_rad, -PI).clamp(-PI, PI);
                let hi = sanitize_f32(max_angle_rad, PI).clamp(lo, PI);
                let clamped_angle = angle.clamp(lo, hi);
                let swing_angle = 2.0 * swing.w.clamp(-1.0, 1.0).acos();
                let was_clamped = swing_angle > 1.0e-4 || (clamped_angle - angle).abs() > 1.0e-5;
                let clamped_delta = Quat::from_axis_angle(ax, clamped_angle);
                (sanitize_quat(rest * clamped_delta), was_clamped)
            }
            Self::Cone {
                twist_axis,
                max_swing_rad,
                min_twist_rad,
                max_twist_rad,
            } => {
                let Some(ta) = twist_axis.try_normalize() else {
                    return (local, false);
                };
                let (swing, twist) = swing_twist_decomposition(delta, ta);
                let max_s = sanitize_f32(max_swing_rad, PI).clamp(0.0, PI);
                let (swing_clamped, swing_hit) = clamp_swing_cone(swing, max_s);

                let twist_angle = signed_twist_angle(twist, ta);
                let t_lo = sanitize_f32(min_twist_rad, -PI).clamp(-PI, PI);
                let t_hi = sanitize_f32(max_twist_rad, PI).clamp(t_lo, PI);
                let twist_clamped_angle = twist_angle.clamp(t_lo, t_hi);
                let twist_hit = (twist_clamped_angle - twist_angle).abs() > 1.0e-5;
                let twist_clamped = Quat::from_axis_angle(ta, twist_clamped_angle);

                let clamped_delta = sanitize_quat(swing_clamped * twist_clamped);
                (sanitize_quat(rest * clamped_delta), swing_hit || twist_hit)
            }
            Self::EllipticalCone {
                twist_axis,
                swing_up_axis,
                max_swing_up_rad,
                max_swing_side_rad,
                min_twist_rad,
                max_twist_rad,
            } => {
                let Some(ta) = twist_axis.try_normalize() else {
                    return (local, false);
                };
                let up_ortho = (swing_up_axis - ta * swing_up_axis.dot(ta))
                    .try_normalize()
                    .unwrap_or_else(|| any_orthogonal(ta));
                let side_ortho = ta.cross(up_ortho).normalize();

                let (swing, twist) = swing_twist_decomposition(delta, ta);
                let (swing_axis, swing_angle) = swing.to_axis_angle();
                let mut swing_hit = false;
                let swing_clamped = if swing_angle > 1.0e-6 {
                    let omega = swing_axis * swing_angle;
                    let a = omega.dot(up_ortho);
                    let b = omega.dot(side_ortho);
                    let ru = sanitize_f32(max_swing_up_rad, PI).clamp(0.0, PI);
                    let rs = sanitize_f32(max_swing_side_rad, PI).clamp(0.0, PI);

                    let (ca, cb, hit) = clamp_to_ellipse(a, b, ru, rs);
                    swing_hit = hit;
                    let clamped_omega = up_ortho * ca + side_ortho * cb;
                    let clamped_ang = clamped_omega.length();
                    if clamped_ang > 1.0e-6 {
                        Quat::from_axis_angle(clamped_omega / clamped_ang, clamped_ang)
                    } else {
                        Quat::IDENTITY
                    }
                } else {
                    Quat::IDENTITY
                };

                let twist_angle = signed_twist_angle(twist, ta);
                let t_lo = sanitize_f32(min_twist_rad, -PI).clamp(-PI, PI);
                let t_hi = sanitize_f32(max_twist_rad, PI).clamp(t_lo, PI);
                let twist_clamped_angle = twist_angle.clamp(t_lo, t_hi);
                let twist_hit = (twist_clamped_angle - twist_angle).abs() > 1.0e-5;
                let twist_clamped = Quat::from_axis_angle(ta, twist_clamped_angle);

                let clamped_delta = sanitize_quat(swing_clamped * twist_clamped);
                (sanitize_quat(rest * clamped_delta), swing_hit || twist_hit)
            }
        }
    }

    /// Measure whether `local_rot` (relative to `rest_rot`) satisfies this constraint
    /// within angular tolerance `tol_rad`.
    pub fn is_satisfied(&self, rest_rot: Quat, local_rot: Quat, tol_rad: f32) -> bool {
        let (clamped, _) = self.clamp(rest_rot, local_rot);
        let diff = sanitize_quat(local_rot).angle_between(clamped);
        diff <= tol_rad.max(0.0)
    }
}

#[inline]
fn clamp_swing_cone(swing: Quat, max_swing_rad: f32) -> (Quat, bool) {
    let mut s = sanitize_quat(swing);
    if s.w < 0.0 {
        s = -s;
    }
    let (axis, angle) = s.to_axis_angle();
    if angle > max_swing_rad + 1.0e-6 {
        if max_swing_rad <= 1.0e-6 {
            (Quat::IDENTITY, true)
        } else {
            (Quat::from_axis_angle(axis, max_swing_rad), true)
        }
    } else {
        (s, false)
    }
}

/// Clamp `(x, y)` inside the axis-aligned ellipse `(x/rx)^2 + (y/ry)^2 <= 1`,
/// gracefully handling degenerate zero radii (`rx == 0` or `ry == 0`).
#[inline]
fn clamp_to_ellipse(x: f32, y: f32, rx: f32, ry: f32) -> (f32, f32, bool) {
    if rx <= 1.0e-6 && ry <= 1.0e-6 {
        return (0.0, 0.0, x.abs() > 1.0e-5 || y.abs() > 1.0e-5);
    }
    if rx <= 1.0e-6 {
        let cy = y.clamp(-ry, ry);
        return (0.0, cy, x.abs() > 1.0e-5 || (cy - y).abs() > 1.0e-5);
    }
    if ry <= 1.0e-6 {
        let cx = x.clamp(-rx, rx);
        return (cx, 0.0, y.abs() > 1.0e-5 || (cx - x).abs() > 1.0e-5);
    }
    let nx = x / rx;
    let ny = y / ry;
    let r2 = nx * nx + ny * ny;
    if r2 > 1.0 + 1.0e-6 {
        let inv = 1.0 / r2.sqrt();
        (x * inv, y * inv, true)
    } else {
        (x, y, false)
    }
}
