//! Core math utilities for procedural IK:
//! - Finite sanitization helpers (`NaN`/`Inf` safety)
//! - Exact shortest-arc rotation with anti-parallel fallback
//! - Exact quaternion swing-twist decomposition
//! - Analytical critically damped springs (scalar, `Vec3`, exponential-map `Quat`)
//! - Deterministic `SplitMix64` PRNG for reproducible procedural eye saccades

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::{LN_2, PI};

/// Minimum squared vector length considered non-degenerate.
pub const EPS_LEN_SQ: f32 = 1.0e-10;
/// Minimum scalar denominator considered non-zero.
pub const EPS_SCALAR: f32 = 1.0e-6;

/// Replace non-finite scalar values with `fallback`.
#[inline]
pub fn sanitize_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

/// Replace non-finite components of `v` with `fallback` components.
#[inline]
pub fn sanitize_vec3(v: Vec3, fallback: Vec3) -> Vec3 {
    Vec3::new(
        sanitize_f32(v.x, fallback.x),
        sanitize_f32(v.y, fallback.y),
        sanitize_f32(v.z, fallback.z),
    )
}

/// Normalize a quaternion safely, returning [`Quat::IDENTITY`] if degenerate or non-finite.
#[inline]
pub fn sanitize_quat(q: Quat) -> Quat {
    if q.is_finite() && q.length_squared() > EPS_LEN_SQ {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

/// Return a unit vector orthogonal to unit vector `n`.
#[inline]
pub fn any_orthogonal(n: Vec3) -> Vec3 {
    let helper = if n.x.abs() < 0.8 { Vec3::X } else { Vec3::Y };
    let perp = n.cross(helper);
    if perp.length_squared() > EPS_LEN_SQ {
        perp.normalize()
    } else {
        Vec3::Z
    }
}

/// Shortest-arc rotation mapping unit vector `from` to unit vector `to`,
/// using `fallback_axis` when `from` and `to` are nearly anti-parallel ($180^\circ$).
#[inline]
pub fn shortest_arc_with_fallback(from: Vec3, to: Vec3, fallback_axis: Option<Vec3>) -> Quat {
    let f = match from.try_normalize() {
        Some(v) => v,
        None => return Quat::IDENTITY,
    };
    let t = match to.try_normalize() {
        Some(v) => v,
        None => return Quat::IDENTITY,
    };
    let dot = f.dot(t).clamp(-1.0, 1.0);
    if dot > 1.0 - 1.0e-6 {
        return Quat::IDENTITY;
    }
    if dot < -1.0 + 1.0e-5 {
        let axis = fallback_axis
            .and_then(|a| {
                let ortho = a - f * a.dot(f);
                ortho.try_normalize()
            })
            .unwrap_or_else(|| any_orthogonal(f));
        return Quat::from_axis_angle(axis, PI);
    }
    Quat::from_rotation_arc(f, t)
}

/// Exact swing-twist decomposition of rotation `q` around unit `twist_axis`:
/// `q == swing * twist`, where `twist` rotates purely around `twist_axis` and
/// `swing` rotates around an axis orthogonal to `twist_axis`.
///
/// Both returned quaternions are unit length with non-negative `w` (shortest arc).
#[inline]
pub fn swing_twist_decomposition(q: Quat, twist_axis: Vec3) -> (Quat, Quat) {
    let mut qn = sanitize_quat(q);
    if qn.w < 0.0 {
        qn = -qn;
    }
    let axis = match twist_axis.try_normalize() {
        Some(a) => a,
        None => return (qn, Quat::IDENTITY),
    };
    let ra = Vec3::new(qn.x, qn.y, qn.z);
    let proj = axis * ra.dot(axis);
    let twist_raw = Quat::from_xyzw(proj.x, proj.y, proj.z, qn.w);
    let twist = if twist_raw.length_squared() > EPS_LEN_SQ {
        let mut t = twist_raw.normalize();
        if t.w < 0.0 {
            t = -t;
        }
        t
    } else {
        // Pure 180-degree swing perpendicular to twist_axis
        Quat::IDENTITY
    };
    let mut swing = sanitize_quat(qn * twist.conjugate());
    if swing.w < 0.0 {
        swing = -swing;
    }
    (swing, twist)
}

/// Extract signed angle in `[-PI, PI]` of a pure twist quaternion around unit `axis`.
#[inline]
pub fn signed_twist_angle(twist: Quat, axis: Vec3) -> f32 {
    let mut t = sanitize_quat(twist);
    if t.w < 0.0 {
        t = -t;
    }
    let sin_half = Vec3::new(t.x, t.y, t.z).dot(axis);
    2.0 * sin_half.atan2(t.w)
}

/// Logarithm of a unit quaternion in exponential-map (scaled axis-angle) space,
/// always taking the shortest arc (`||log(q)|| <= PI`).
#[inline]
pub fn quat_log_shortest(q: Quat) -> Vec3 {
    let mut qn = sanitize_quat(q);
    if qn.w < 0.0 {
        qn = -qn;
    }
    let v = Vec3::new(qn.x, qn.y, qn.z);
    let sin_half = v.length();
    if sin_half < 1.0e-6 {
        // Small-angle Taylor approximation: angle * axis ≈ 2 * v
        return v * 2.0;
    }
    let angle = 2.0 * sin_half.atan2(qn.w);
    (v / sin_half) * angle
}

/// Exponential map from scaled axis-angle vector to unit quaternion.
#[inline]
pub fn quat_exp(scaled_axis: Vec3) -> Quat {
    let s = sanitize_vec3(scaled_axis, Vec3::ZERO);
    let angle = s.length();
    if angle < 1.0e-6 {
        return Quat::IDENTITY;
    }
    Quat::from_axis_angle(s / angle, angle)
}

/// Shortest-arc SLERP ensuring positive dot product and sanitized outputs.
#[inline]
pub fn slerp_shortest(a: Quat, b: Quat, t: f32) -> Quat {
    let qa = sanitize_quat(a);
    let mut qb = sanitize_quat(b);
    if qa.dot(qb) < 0.0 {
        qb = -qb;
    }
    qa.slerp(qb, sanitize_f32(t, 0.0).clamp(0.0, 1.0))
        .normalize()
}

/// Convert half-life in seconds to critically damped spring angular frequency `omega`.
///
/// For a critically damped oscillator `x(t) = (1 + omega * t) * exp(-omega * t)`:
/// solving `(1 + u) * exp(-u) = 0.5` gives `u ≈ 1.67834699`, or the common
/// game-animation convention `omega = 2 * ln(2) / half_life` (used by Daniel Holden /
/// Orange Duck & Unreal Inertialization). Using `1.67834699 / half_life` makes the
/// true step-response reach 50% at `t = half_life`!
#[inline]
pub fn halflife_to_omega(half_life_s: f32) -> f32 {
    const CRITICALLY_DAMPED_HALFLIFE_COEFF: f32 = 1.678_347;
    CRITICALLY_DAMPED_HALFLIFE_COEFF / half_life_s.max(1.0e-5)
}

/// Alternative exponential damping rate `ln(2) / half_life` for first-order decay.
#[inline]
pub fn halflife_to_decay(half_life_s: f32) -> f32 {
    LN_2 / half_life_s.max(1.0e-5)
}

/// Analytical critically damped 1D spring.
///
/// Unconditionally stable for any `dt >= 0`, C1-continuous, and guaranteed
/// non-overshooting for step targets from rest (`velocity == 0`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScalarSpring {
    pub value: f32,
    pub velocity: f32,
}

impl ScalarSpring {
    pub const fn new(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
        }
    }

    pub fn reset(&mut self, value: f32) {
        self.value = sanitize_f32(value, 0.0);
        self.velocity = 0.0;
    }

    /// Advance the spring toward `target` over `dt` seconds with the given `half_life_s`.
    /// If `half_life_s <= 1e-5`, snaps immediately to `target`.
    pub fn step(&mut self, target: f32, dt: f32, half_life_s: f32) -> f32 {
        let tgt = sanitize_f32(target, self.value);
        let safe_dt = sanitize_f32(dt, 0.0).max(0.0);
        if safe_dt == 0.0 {
            return self.value;
        }
        if !half_life_s.is_finite() || half_life_s <= 1.0e-5 {
            self.value = tgt;
            self.velocity = 0.0;
            return self.value;
        }
        let w = halflife_to_omega(half_life_s);
        let j0 = self.value - tgt;
        let j1 = self.velocity + j0 * w;
        let e = (-w * safe_dt).exp();
        self.value = tgt + (j0 + j1 * safe_dt) * e;
        self.velocity = (self.velocity - j1 * w * safe_dt) * e;
        self.value
    }
}

/// Analytical critically damped 3D vector spring.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec3Spring {
    pub value: Vec3,
    pub velocity: Vec3,
}

impl Vec3Spring {
    pub const fn new(initial: Vec3) -> Self {
        Self {
            value: initial,
            velocity: Vec3::ZERO,
        }
    }

    pub fn reset(&mut self, value: Vec3) {
        self.value = sanitize_vec3(value, Vec3::ZERO);
        self.velocity = Vec3::ZERO;
    }

    pub fn step(&mut self, target: Vec3, dt: f32, half_life_s: f32) -> Vec3 {
        let tgt = sanitize_vec3(target, self.value);
        let safe_dt = sanitize_f32(dt, 0.0).max(0.0);
        if safe_dt == 0.0 {
            return self.value;
        }
        if !half_life_s.is_finite() || half_life_s <= 1.0e-5 {
            self.value = tgt;
            self.velocity = Vec3::ZERO;
            return self.value;
        }
        let w = halflife_to_omega(half_life_s);
        let j0 = self.value - tgt;
        let j1 = self.velocity + j0 * w;
        let e = (-w * safe_dt).exp();
        self.value = tgt + (j0 + j1 * safe_dt) * e;
        self.velocity = (self.velocity - j1 * w * safe_dt) * e;
        self.value
    }
}

/// Analytical critically damped quaternion spring in exponential-map space.
///
/// Tracks `target` along the shortest geodesic arc with continuous angular
/// velocity and zero overshoot from rest.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuatSpring {
    pub value: Quat,
    /// Angular velocity in radians/second (axis-angle vector).
    pub angular_velocity: Vec3,
}

impl Default for QuatSpring {
    fn default() -> Self {
        Self::identity()
    }
}

impl QuatSpring {
    pub const fn identity() -> Self {
        Self {
            value: Quat::IDENTITY,
            angular_velocity: Vec3::ZERO,
        }
    }

    pub fn new(initial: Quat) -> Self {
        Self {
            value: sanitize_quat(initial),
            angular_velocity: Vec3::ZERO,
        }
    }

    pub fn reset(&mut self, value: Quat) {
        self.value = sanitize_quat(value);
        self.angular_velocity = Vec3::ZERO;
    }

    /// Advance the rotational spring toward `target` over `dt` seconds.
    pub fn step(&mut self, target: Quat, dt: f32, half_life_s: f32) -> Quat {
        let tgt = sanitize_quat(target);
        let safe_dt = sanitize_f32(dt, 0.0).max(0.0);
        if safe_dt == 0.0 {
            return self.value;
        }
        if !half_life_s.is_finite() || half_life_s <= 1.0e-5 {
            self.value = tgt;
            self.angular_velocity = Vec3::ZERO;
            return self.value;
        }
        let w = halflife_to_omega(half_life_s);
        // Error rotation taking target -> current: q_err = current * target^-1
        let q_err = sanitize_quat(self.value * tgt.conjugate());
        let j0 = quat_log_shortest(q_err);
        let j1 = self.angular_velocity + j0 * w;
        let e = (-w * safe_dt).exp();
        let new_err = (j0 + j1 * safe_dt) * e;
        self.angular_velocity = (self.angular_velocity - j1 * w * safe_dt) * e;
        self.value = sanitize_quat(quat_exp(new_err) * tgt);
        self.value
    }
}

/// Deterministic `SplitMix64` PRNG (fixed-seed, platform-independent, zero deps).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    pub const fn new(seed: u64) -> Self {
        Self {
            state: seed.wrapping_add(0x9E37_79B9_7F4A_7C15),
        }
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform float in `[0.0, 1.0)`.
    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        // Use top 24 bits for exact IEEE-754 mantissa uniformity.
        let bits = (self.next_u64() >> 40) as u32;
        (bits as f32) * (1.0 / ((1u32 << 24) as f32))
    }

    /// Uniform float in `[min, max]`.
    #[inline]
    pub fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.next_f32()
    }
}
