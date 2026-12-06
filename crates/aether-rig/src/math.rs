//! Pure-math transform, quaternion, swing-twist, and cross-convention coordinate basis utilities.
//!
//! Aether's canonical retargeting space is **right-handed, Y-up, +Z-forward**, in metres.
//! To transfer animations cleanly across rigs authored in different DCCs or engines
//! (Mixamo/glTF/VRM, Unreal Z-up LH, Unity Y-up LH, Blender Z-up RH, Maya Y-up RH),
//! [`AxisConvention`] supplies an exact orthogonal `Mat3` basis map `B` from source space
//! to canonical space. Conjugating any rotation matrix `R` by `B` (`B * R * B^T`) is an
//! exact `SO(3)` group homomorphism regardless of whether `det(B) = +1` (right-handed) or
//! `det(B) = -1` (left-handed).

use glam::{Mat3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

/// Minimum squared vector length treated as non-degenerate.
pub const EPS_LEN_SQ: f32 = 1.0e-10;

/// Minimum scalar magnitude treated as non-zero.
pub const EPS_SCALAR: f32 = 1.0e-6;

/// Signed cardinal axis used to describe arbitrary coordinate conventions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignedAxis {
    PosX,
    NegX,
    PosY,
    NegY,
    PosZ,
    NegZ,
}

impl SignedAxis {
    /// Unit vector corresponding to this signed axis.
    #[inline]
    pub const fn to_vec3(self) -> Vec3 {
        match self {
            Self::PosX => Vec3::X,
            Self::NegX => Vec3::NEG_X,
            Self::PosY => Vec3::Y,
            Self::NegY => Vec3::NEG_Y,
            Self::PosZ => Vec3::Z,
            Self::NegZ => Vec3::NEG_Z,
        }
    }
}

/// Coordinate system convention of a skeleton or animation source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AxisConvention {
    /// Aether, glTF 2.0, Mixamo (post-import), VRM 1.0: Right-handed, +Y up, +Z forward.
    #[default]
    RightHandedYUpPosZ,
    /// OpenGL / Maya camera-facing / VRM 0.x: Right-handed, +Y up, -Z forward.
    RightHandedYUpNegZ,
    /// Blender native: Right-handed, +Z up, -Y forward.
    RightHandedZUpNegY,
    /// Right-handed Z-up with +Y forward.
    RightHandedZUpPosY,
    /// Unity native: Left-handed, +Y up, +Z forward.
    LeftHandedYUpPosZ,
    /// Unreal Engine skeletal-mesh space: Left-handed, +Z up, +Y forward.
    LeftHandedZUpPosY,
    /// Unreal Engine actor space: Left-handed, +Z up, +X forward.
    LeftHandedZUpPosX,
    /// Arbitrary orthonormal signed-axis convention.
    Custom {
        up: SignedAxis,
        forward: SignedAxis,
        right_handed: bool,
    },
}

impl AxisConvention {
    /// Unit up axis in the skeleton's native coordinate system.
    #[inline]
    pub const fn up_axis(self) -> Vec3 {
        match self {
            Self::RightHandedYUpPosZ | Self::RightHandedYUpNegZ | Self::LeftHandedYUpPosZ => {
                Vec3::Y
            }
            Self::RightHandedZUpNegY
            | Self::RightHandedZUpPosY
            | Self::LeftHandedZUpPosY
            | Self::LeftHandedZUpPosX => Vec3::Z,
            Self::Custom { up, .. } => up.to_vec3(),
        }
    }

    /// Unit forward axis (character facing direction) in the skeleton's native coordinate system.
    #[inline]
    pub const fn forward_axis(self) -> Vec3 {
        match self {
            Self::RightHandedYUpPosZ | Self::LeftHandedYUpPosZ => Vec3::Z,
            Self::RightHandedYUpNegZ => Vec3::NEG_Z,
            Self::RightHandedZUpNegY => Vec3::NEG_Y,
            Self::RightHandedZUpPosY | Self::LeftHandedZUpPosY => Vec3::Y,
            Self::LeftHandedZUpPosX => Vec3::X,
            Self::Custom { forward, .. } => forward.to_vec3(),
        }
    }

    /// True if the coordinate convention is right-handed.
    #[inline]
    pub const fn is_right_handed(self) -> bool {
        match self {
            Self::RightHandedYUpPosZ
            | Self::RightHandedYUpNegZ
            | Self::RightHandedZUpNegY
            | Self::RightHandedZUpPosY => true,
            Self::LeftHandedYUpPosZ | Self::LeftHandedZUpPosY | Self::LeftHandedZUpPosX => false,
            Self::Custom { right_handed, .. } => right_handed,
        }
    }

    /// Character's anatomical left axis in the skeleton's native coordinate system.
    ///
    /// Standing facing `forward` with head toward `up`:
    /// - In a right-handed frame, anatomical left is `up.cross(forward)` (`+X` for Y-up, +Z-fwd).
    /// - In a left-handed frame, anatomical left is `forward.cross(up)` (`-X` for Y-up, +Z-fwd).
    #[inline]
    pub fn anatomical_left_axis(self) -> Vec3 {
        let u = self.up_axis();
        let f = self.forward_axis();
        let raw = if self.is_right_handed() {
            u.cross(f)
        } else {
            f.cross(u)
        };
        raw.try_normalize().unwrap_or(Vec3::X)
    }

    /// Orthogonal `3x3` basis matrix `B` mapping native vectors into canonical Aether space
    /// (right-handed, `+X` anatomical left, `+Y` up, `+Z` forward): `v_canon = B * v_native`.
    ///
    /// Because `B` is orthogonal (`B^-1 = B^T`), `B * R * B^T` maps rotations from native space
    /// into canonical space with `det = +1` even across handedness changes.
    #[inline]
    pub fn to_canonical_mat3(self) -> Mat3 {
        let left = self.anatomical_left_axis();
        let up = self.up_axis();
        let fwd = self.forward_axis();
        // Rows of B are (left, up, fwd), so B * left = +X, B * up = +Y, B * fwd = +Z.
        Mat3::from_cols(left, up, fwd).transpose()
    }

    /// Inverse orthogonal basis matrix `B^T` mapping canonical vectors into native space.
    #[inline]
    pub fn from_canonical_mat3(self) -> Mat3 {
        self.to_canonical_mat3().transpose()
    }

    /// Convert a native position or translation vector into canonical space.
    #[inline]
    pub fn point_to_canonical(self, v: Vec3) -> Vec3 {
        self.to_canonical_mat3() * v
    }

    /// Convert a canonical position or translation vector back into native space.
    #[inline]
    pub fn point_from_canonical(self, v: Vec3) -> Vec3 {
        self.from_canonical_mat3() * v
    }

    /// Convert a native rotation quaternion into canonical space via `B * R * B^T`.
    #[inline]
    pub fn quat_to_canonical(self, q: Quat) -> Quat {
        if matches!(self, Self::RightHandedYUpPosZ) {
            return sanitize_quat(q);
        }
        let b = self.to_canonical_mat3();
        let r = Mat3::from_quat(sanitize_quat(q));
        let canon_r = b * r * b.transpose();
        sanitize_quat(Quat::from_mat3(&canon_r))
    }

    /// Convert a canonical rotation quaternion back into native space via `B^T * R * B`.
    #[inline]
    pub fn quat_from_canonical(self, q: Quat) -> Quat {
        if matches!(self, Self::RightHandedYUpPosZ) {
            return sanitize_quat(q);
        }
        let bt = self.from_canonical_mat3();
        let r = Mat3::from_quat(sanitize_quat(q));
        let native_r = bt * r * bt.transpose();
        sanitize_quat(Quat::from_mat3(&native_r))
    }
}

/// Rigid-plus-scale local or world joint transform (TRS).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    #[inline]
    pub fn from_trs(translation: Vec3, rotation: Quat, scale: Vec3) -> Self {
        Self {
            translation,
            rotation,
            scale,
        }
    }

    #[inline]
    pub fn from_translation(translation: Vec3) -> Self {
        Self {
            translation,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }

    #[inline]
    pub fn from_rotation_translation(rotation: Quat, translation: Vec3) -> Self {
        Self {
            translation,
            rotation,
            scale: Vec3::ONE,
        }
    }

    /// Sanitized copy replacing non-finite values with identity defaults and unit-normalizing rotation.
    #[inline]
    pub fn sanitized(self) -> Self {
        Self {
            translation: sanitize_vec3(self.translation, Vec3::ZERO),
            rotation: sanitize_quat(self.rotation),
            scale: sanitize_vec3(self.scale, Vec3::ONE),
        }
    }

    /// True if all components of translation, rotation, and scale are finite.
    #[inline]
    pub fn is_finite(self) -> bool {
        self.translation.is_finite() && self.rotation.is_finite() && self.scale.is_finite()
    }

    /// Compose `self * child` (child evaluated inside `self`'s local coordinate frame).
    #[inline]
    pub fn mul_transform(self, child: Self) -> Self {
        let r_self = sanitize_quat(self.rotation);
        let r_child = sanitize_quat(child.rotation);
        Self {
            translation: self.translation + r_self * (self.scale * child.translation),
            rotation: sanitize_quat(r_self * r_child),
            scale: self.scale * child.scale,
        }
    }

    /// Transform a point from local space into parent/world space.
    #[inline]
    pub fn transform_point(self, p: Vec3) -> Vec3 {
        self.translation + sanitize_quat(self.rotation) * (self.scale * p)
    }

    /// Transform a point from parent/world space into local space.
    #[inline]
    pub fn inverse_transform_point(self, p: Vec3) -> Vec3 {
        let inv_scale = Vec3::new(
            if self.scale.x.abs() > EPS_SCALAR {
                1.0 / self.scale.x
            } else {
                0.0
            },
            if self.scale.y.abs() > EPS_SCALAR {
                1.0 / self.scale.y
            } else {
                0.0
            },
            if self.scale.z.abs() > EPS_SCALAR {
                1.0 / self.scale.z
            } else {
                0.0
            },
        );
        inv_scale * (sanitize_quat(self.rotation).conjugate() * (p - self.translation))
    }

    /// Convert to column-major 4x4 matrix.
    #[inline]
    pub fn to_mat4(self) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            self.scale,
            sanitize_quat(self.rotation),
            self.translation,
        )
    }

    /// Blend `self` toward `other` by `weight` in `[0, 1]` using shortest-arc SLERP.
    #[inline]
    pub fn blend(self, other: Self, weight: f32) -> Self {
        let w = sanitize_f32(weight, 0.0).clamp(0.0, 1.0);
        Self {
            translation: self.translation.lerp(other.translation, w),
            rotation: slerp_shortest(self.rotation, other.rotation, w),
            scale: self.scale.lerp(other.scale, w),
        }
    }
}

/// Replace NaN/Inf with `fallback`.
#[inline]
pub fn sanitize_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

/// Replace non-finite vector components with `fallback`.
#[inline]
pub fn sanitize_vec3(v: Vec3, fallback: Vec3) -> Vec3 {
    Vec3::new(
        if v.x.is_finite() { v.x } else { fallback.x },
        if v.y.is_finite() { v.y } else { fallback.y },
        if v.z.is_finite() { v.z } else { fallback.z },
    )
}

/// Normalize quaternion into canonical positive-`w` hemisphere; returns identity if degenerate.
#[inline]
pub fn sanitize_quat(q: Quat) -> Quat {
    if !q.is_finite() {
        return Quat::IDENTITY;
    }
    let len_sq = q.length_squared();
    if len_sq <= EPS_LEN_SQ {
        return Quat::IDENTITY;
    }
    let n = q / len_sq.sqrt();
    if n.w < 0.0 {
        -n
    } else {
        n
    }
}

/// Shortest-arc quaternion SLERP with finite sanitization.
#[inline]
pub fn slerp_shortest(a: Quat, b: Quat, t: f32) -> Quat {
    let qa = sanitize_quat(a);
    let mut qb = sanitize_quat(b);
    if qa.dot(qb) < 0.0 {
        qb = -qb;
    }
    let alpha = sanitize_f32(t, 0.0).clamp(0.0, 1.0);
    sanitize_quat(qa.slerp(qb, alpha))
}

/// Shortest angular distance between two quaternions in radians (`[0, PI]`).
#[inline]
pub fn quat_angle_between(a: Quat, b: Quat) -> f32 {
    let qa = sanitize_quat(a);
    let qb = sanitize_quat(b);
    let dot = qa.dot(qb).abs().clamp(0.0, 1.0);
    2.0 * dot.acos()
}

/// Shortest-arc rotation taking unit direction `from` onto unit direction `to`.
/// Handles anti-parallel (`180 deg`) directions deterministically without NaN.
#[inline]
pub fn rotation_arc_safe(from: Vec3, to: Vec3) -> Quat {
    let Some(a) = from.try_normalize() else {
        return Quat::IDENTITY;
    };
    let Some(b) = to.try_normalize() else {
        return Quat::IDENTITY;
    };
    let dot = a.dot(b).clamp(-1.0, 1.0);
    if dot > 1.0 - 1.0e-6 {
        return Quat::IDENTITY;
    }
    if dot < -1.0 + 1.0e-6 {
        let ortho = if a.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
        let axis = a.cross(ortho).normalize();
        return sanitize_quat(Quat::from_axis_angle(axis, PI));
    }
    sanitize_quat(Quat::from_rotation_arc(a, b))
}

/// Decompose rotation `q` into `(swing, twist)` such that `q == swing * twist`,
/// where `twist` rotates purely around unit `axis` and `swing` rotates perpendicular to `axis`.
pub fn swing_twist_decomposition(q: Quat, axis: Vec3) -> (Quat, Quat) {
    let qn = sanitize_quat(q);
    let Some(ax) = axis.try_normalize() else {
        return (qn, Quat::IDENTITY);
    };
    let rot_axis = Vec3::new(qn.x, qn.y, qn.z);
    let proj = ax * rot_axis.dot(ax);
    let raw_twist = Quat::from_xyzw(proj.x, proj.y, proj.z, qn.w);
    let twist = if raw_twist.length_squared() <= EPS_LEN_SQ {
        Quat::IDENTITY
    } else {
        sanitize_quat(raw_twist)
    };
    let swing = sanitize_quat(qn * twist.conjugate());
    (swing, twist)
}

/// Extract the signed axial twist angle in radians (`[-PI, PI]`) of `q` around unit `axis`.
pub fn signed_twist_angle(q: Quat, axis: Vec3) -> f32 {
    let Some(ax) = axis.try_normalize() else {
        return 0.0;
    };
    let (_, twist) = swing_twist_decomposition(q, ax);
    let sin_half = Vec3::new(twist.x, twist.y, twist.z).dot(ax);
    let cos_half = twist.w;
    2.0 * sin_half.atan2(cos_half)
}

/// Extract the unsigned angular magnitude of a rotation quaternion in radians (`[0, PI]`).
#[inline]
pub fn quat_angle(q: Quat) -> f32 {
    let qn = sanitize_quat(q);
    2.0 * qn.w.clamp(-1.0, 1.0).acos()
}

/// Angle between two vectors in degrees (`[0, 180]`), returning `0.0` if either vector is degenerate.
#[inline]
pub fn angle_between_deg(a: Vec3, b: Vec3) -> f32 {
    let (Some(na), Some(nb)) = (a.try_normalize(), b.try_normalize()) else {
        return 0.0;
    };
    na.dot(nb).clamp(-1.0, 1.0).acos().to_degrees()
}

/// Clamp a local delta rotation quaternion to swing/twist limits around a primary bone `twist_axis`.
///
/// `max_swing_rad`: maximum cone half-angle in radians (`[0, PI]`).
/// `min_twist_rad` / `max_twist_rad`: signed axial twist range in radians (`[-PI, PI]`).
pub fn clamp_swing_twist(
    q: Quat,
    twist_axis: Vec3,
    max_swing_rad: f32,
    min_twist_rad: f32,
    max_twist_rad: f32,
) -> Quat {
    let Some(ax) = twist_axis.try_normalize() else {
        return sanitize_quat(q);
    };
    let (swing, twist) = swing_twist_decomposition(q, ax);

    // Clamp swing magnitude
    let swing_ang = quat_angle(swing);
    let clamped_swing = if swing_ang > max_swing_rad.max(0.0) && swing_ang > EPS_SCALAR {
        let (s_axis, _) = swing.to_axis_angle();
        if let Some(sa) = s_axis.try_normalize() {
            Quat::from_axis_angle(sa, max_swing_rad.clamp(0.0, PI))
        } else {
            Quat::IDENTITY
        }
    } else {
        swing
    };

    // Clamp signed twist
    let t_ang = signed_twist_angle(twist, ax);
    let clamped_t_ang = t_ang.clamp(min_twist_rad, max_twist_rad);
    let clamped_twist = Quat::from_axis_angle(ax, clamped_t_ang);

    sanitize_quat(clamped_swing * clamped_twist)
}
