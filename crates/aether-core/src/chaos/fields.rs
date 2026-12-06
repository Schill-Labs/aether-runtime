//! Force fields: radial impulse, directional wind (with noise), vortex, attractor, kill
//! volume and strain field. Evaluated per target (debris, cloth, soft body, ragdoll, world
//! body, destructible) with falloff shapes and layer masks.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

pub const MASK_DEBRIS: u32 = 1;
pub const MASK_CLOTH: u32 = 2;
pub const MASK_SOFT: u32 = 4;
pub const MASK_RAGDOLL: u32 = 8;
pub const MASK_DESTRUCT: u32 = 16;
pub const MASK_WORLD: u32 = 32;
pub const MASK_ALL: u32 = 63;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum FieldShape {
    /// Affects everything, no spatial falloff.
    Global,
    Sphere { radius: f32 },
    /// Oriented box (half extents) in the field's frame.
    Box { half: [f32; 3] },
    /// Capsule along the field's local Y axis.
    Capsule { radius: f32, half_height: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldFalloff {
    None,
    Linear,
    Quadratic,
    /// Smoothstep from the edge inwards.
    Smooth,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Noise {
    /// 0..1 fraction of the base strength that the noise modulates.
    pub amplitude: f32,
    /// Spatial frequency (1/m).
    pub frequency: f32,
    /// Scroll speed of the noise pattern (m/s along the field direction).
    pub speed: f32,
    pub seed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum FieldKind {
    /// Push away from the centre. `impulse = true` applies a one-shot velocity change of
    /// `strength` m/s (at full falloff) on the first step; otherwise `strength` is an
    /// acceleration in m/s^2 applied every step.
    Radial { strength: f32, impulse: bool },
    /// Wind: a velocity field. Targets feel a drag acceleration toward it.
    Directional { direction: [f32; 3], speed: f32, noise: Option<Noise> },
    /// Swirl around the field's local Y axis; `inward` adds a radial pull.
    Vortex { strength: f32, inward: f32 },
    /// Pull toward the centre: `strength / (r^2 + softening^2)`.
    Attractor { strength: f32, softening: f32 },
    /// Removes anything that enters.
    Kill,
    /// Damages destructibles: `rate` N*s of impulse per second at full falloff.
    Strain { rate: f32 },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Field {
    pub kind: FieldKind,
    pub shape: FieldShape,
    pub falloff: FieldFalloff,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub mask: u32,
    /// Seconds until the field removes itself; `None` = permanent.
    pub lifetime: Option<f32>,
    pub enabled: bool,
    #[serde(skip)]
    pub age: f32,
}

impl Field {
    pub fn new(kind: FieldKind, shape: FieldShape, position: Vec3) -> Self {
        Self {
            kind,
            shape,
            falloff: FieldFalloff::Linear,
            position: position.to_array(),
            rotation: Quat::IDENTITY.to_array(),
            mask: MASK_ALL,
            lifetime: None,
            enabled: true,
            age: 0.0,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let p = Vec3::from_array(self.position);
        if !p.is_finite() || !Quat::from_array(self.rotation).is_finite() {
            return Err("field transform must be finite".into());
        }
        let ok = |v: f32| v.is_finite();
        match self.shape {
            FieldShape::Global => {}
            FieldShape::Sphere { radius } => {
                if !ok(radius) || radius <= 0.0 {
                    return Err("sphere radius must be > 0".into());
                }
            }
            FieldShape::Box { half } => {
                if half.iter().any(|h| !ok(*h) || *h <= 0.0) {
                    return Err("box half extents must be > 0".into());
                }
            }
            FieldShape::Capsule { radius, half_height } => {
                if !ok(radius) || radius <= 0.0 || !ok(half_height) || half_height < 0.0 {
                    return Err("capsule dimensions invalid".into());
                }
            }
        }
        match self.kind {
            FieldKind::Radial { strength, .. } if !ok(strength) => Err("strength must be finite".into()),
            FieldKind::Directional { direction, speed, .. } => {
                if direction.iter().any(|d| !ok(*d)) || !ok(speed) {
                    Err("wind must be finite".into())
                } else {
                    Ok(())
                }
            }
            FieldKind::Vortex { strength, inward } if !ok(strength) || !ok(inward) => {
                Err("vortex values must be finite".into())
            }
            FieldKind::Attractor { strength, softening } if !ok(strength) || !ok(softening) => {
                Err("attractor values must be finite".into())
            }
            FieldKind::Strain { rate } if !ok(rate) => Err("strain rate must be finite".into()),
            _ => Ok(()),
        }
    }

    fn rot(&self) -> Quat {
        Quat::from_array(self.rotation).normalize()
    }

    /// Weight in `[0,1]` at `p` (1 at the core, 0 at/after the edge), plus the field-local
    /// position. `None` when outside.
    fn weight(&self, p: Vec3) -> Option<(f32, Vec3)> {
        let c = Vec3::from_array(self.position);
        let local = self.rot().conjugate() * (p - c);
        // Normalised distance in [0,1] (0 centre, 1 edge).
        let t = match self.shape {
            FieldShape::Global => 0.0,
            FieldShape::Sphere { radius } => local.length() / radius,
            FieldShape::Box { half } => {
                let q = local.abs() / Vec3::from_array(half);
                q.max_element()
            }
            FieldShape::Capsule { radius, half_height } => {
                let y = local.y.clamp(-half_height, half_height);
                (local - Vec3::new(0.0, y, 0.0)).length() / radius
            }
        };
        if t >= 1.0 {
            return None;
        }
        let w = match self.falloff {
            FieldFalloff::None => 1.0,
            FieldFalloff::Linear => 1.0 - t,
            FieldFalloff::Quadratic => (1.0 - t) * (1.0 - t),
            FieldFalloff::Smooth => {
                let s = 1.0 - t;
                s * s * (3.0 - 2.0 * s)
            }
        };
        Some((w, local))
    }
}

/// Combined effect of all fields on one point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FieldSample {
    /// Acceleration (m/s^2), already scaled by the step where the field is an impulse.
    pub accel: Vec3,
    /// Instantaneous velocity change (m/s) from one-shot impulses this step.
    pub delta_v: Vec3,
    /// Wind velocity at the point (zero when no wind field covers it).
    pub wind: Vec3,
    pub kill: bool,
}

fn hash3(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f)
        ^ seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    (h & 0x00ff_ffff) as f32 / 0x0100_0000 as f32 * 2.0 - 1.0
}

/// Smooth value noise in `[-1, 1]`.
pub fn value_noise(p: Vec3, seed: u32) -> f32 {
    let f = p.floor();
    let (ix, iy, iz) = (f.x as i32, f.y as i32, f.z as i32);
    let t = p - f;
    let s = t * t * (Vec3::splat(3.0) - 2.0 * t);
    let mut acc = 0.0;
    for dz in 0..2 {
        for dy in 0..2 {
            for dx in 0..2 {
                let w = (if dx == 0 { 1.0 - s.x } else { s.x })
                    * (if dy == 0 { 1.0 - s.y } else { s.y })
                    * (if dz == 0 { 1.0 - s.z } else { s.z });
                acc += w * hash3(ix + dx, iy + dy, iz + dz, seed);
            }
        }
    }
    acc
}

/// Evaluate every field for a target class at `p` at simulation time `time`.
pub fn sample_fields<'a>(
    fields: impl Iterator<Item = &'a Field>,
    mask: u32,
    p: Vec3,
    time: f32,
    dt: f32,
) -> FieldSample {
    let mut out = FieldSample::default();
    for f in fields {
        if !f.enabled || f.mask & mask == 0 {
            continue;
        }
        let Some((w, local)) = f.weight(p) else { continue };
        let c = Vec3::from_array(f.position);
        let rot = f.rot();
        match f.kind {
            FieldKind::Radial { strength, impulse } => {
                let d = (p - c).try_normalize().unwrap_or(Vec3::Y);
                if impulse {
                    // One-shot: only on the field's first step.
                    if f.age < dt {
                        out.delta_v += d * (strength * w);
                    }
                } else {
                    out.accel += d * (strength * w);
                }
            }
            FieldKind::Directional { direction, speed, noise } => {
                let dir = Vec3::from_array(direction).normalize_or_zero();
                let mut s = speed * w;
                if let Some(n) = noise {
                    let q = p * n.frequency - dir * (n.speed * time * n.frequency);
                    s *= 1.0 + n.amplitude.clamp(0.0, 1.0) * value_noise(q, n.seed);
                    // Gusts also wobble the direction a little.
                    let wob = Vec3::new(
                        value_noise(q + Vec3::new(31.0, 0.0, 0.0), n.seed ^ 1),
                        value_noise(q + Vec3::new(0.0, 47.0, 0.0), n.seed ^ 2),
                        value_noise(q + Vec3::new(0.0, 0.0, 59.0), n.seed ^ 3),
                    ) * (0.25 * n.amplitude.clamp(0.0, 1.0));
                    out.wind += (dir + wob).normalize_or_zero() * s;
                } else {
                    out.wind += dir * s;
                }
            }
            FieldKind::Vortex { strength, inward } => {
                let radial = Vec3::new(local.x, 0.0, local.z);
                let rl = radial.length();
                if rl > 1.0e-4 {
                    let tangent = Vec3::Y.cross(radial / rl);
                    let a = tangent * strength - (radial / rl) * inward;
                    out.accel += rot * (a * w);
                }
            }
            FieldKind::Attractor { strength, softening } => {
                let to = c - p;
                let r2 = to.length_squared() + softening * softening;
                if r2 > 1.0e-8 {
                    out.accel += to.normalize_or_zero() * (strength * w / r2);
                }
            }
            FieldKind::Kill => out.kill = true,
            FieldKind::Strain { .. } => {}
        }
    }
    out
}

/// Strain (N*s per second) a point receives, for destructible damage.
pub fn strain_rate_at<'a>(fields: impl Iterator<Item = &'a Field>, p: Vec3) -> f32 {
    let mut s = 0.0;
    for f in fields {
        if !f.enabled || f.mask & MASK_DESTRUCT == 0 {
            continue;
        }
        if let FieldKind::Strain { rate } = f.kind {
            if let Some((w, _)) = f.weight(p) {
                s += rate * w;
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(f: Field, p: Vec3, mask: u32) -> FieldSample {
        sample_fields([f].iter(), mask, p, 0.0, 1.0 / 60.0)
    }

    #[test]
    fn radial_falloff_and_mask() {
        let mut f = Field::new(
            FieldKind::Radial { strength: 10.0, impulse: false },
            FieldShape::Sphere { radius: 4.0 },
            Vec3::ZERO,
        );
        let near = one(f, Vec3::new(1.0, 0.0, 0.0), MASK_DEBRIS);
        let far = one(f, Vec3::new(3.0, 0.0, 0.0), MASK_DEBRIS);
        let out = one(f, Vec3::new(5.0, 0.0, 0.0), MASK_DEBRIS);
        assert!(near.accel.x > far.accel.x && far.accel.x > 0.0);
        assert_eq!(out.accel, Vec3::ZERO);
        f.mask = MASK_CLOTH;
        assert_eq!(one(f, Vec3::new(1.0, 0.0, 0.0), MASK_DEBRIS).accel, Vec3::ZERO);
    }

    #[test]
    fn impulse_fires_only_once() {
        let mut f = Field::new(
            FieldKind::Radial { strength: 8.0, impulse: true },
            FieldShape::Global,
            Vec3::ZERO,
        );
        f.falloff = FieldFalloff::None;
        assert!(one(f, Vec3::X, MASK_DEBRIS).delta_v.x > 7.9);
        f.age = 1.0;
        assert_eq!(one(f, Vec3::X, MASK_DEBRIS).delta_v, Vec3::ZERO);
    }

    #[test]
    fn wind_noise_is_bounded_deterministic_and_varies() {
        let f = Field::new(
            FieldKind::Directional {
                direction: [1.0, 0.0, 0.0],
                speed: 10.0,
                noise: Some(Noise { amplitude: 0.8, frequency: 0.5, speed: 3.0, seed: 7 }),
            },
            FieldShape::Global,
            Vec3::ZERO,
        );
        let mut f2 = f;
        f2.falloff = FieldFalloff::None;
        let a = sample_fields([f2].iter(), MASK_CLOTH, Vec3::new(1.0, 2.0, 3.0), 0.5, 0.016);
        let b = sample_fields([f2].iter(), MASK_CLOTH, Vec3::new(1.0, 2.0, 3.0), 0.5, 0.016);
        assert_eq!(a, b);
        let mut speeds = Vec::new();
        for i in 0..20 {
            let s = sample_fields([f2].iter(), MASK_CLOTH, Vec3::new(i as f32, 0.0, 0.0), 0.0, 0.016);
            assert!(s.wind.length() <= 10.0 * 1.8 * 1.1);
            speeds.push(s.wind.length());
        }
        let (mn, mx) = speeds.iter().fold((f32::MAX, f32::MIN), |(a, b), s| (a.min(*s), b.max(*s)));
        assert!(mx - mn > 1.0, "noise should modulate the wind");
    }

    #[test]
    fn vortex_swirls_and_kill_flags() {
        let f = Field::new(
            FieldKind::Vortex { strength: 5.0, inward: 0.0 },
            FieldShape::Sphere { radius: 5.0 },
            Vec3::ZERO,
        );
        let s = one(f, Vec3::new(2.0, 0.0, 0.0), MASK_DEBRIS);
        // Tangent at +X around +Y is -Z.
        assert!(s.accel.z.abs() > 1.0 && s.accel.x.abs() < 1.0e-3);
        let k = Field::new(FieldKind::Kill, FieldShape::Box { half: [1.0, 1.0, 1.0] }, Vec3::ZERO);
        assert!(one(k, Vec3::splat(0.5), MASK_DEBRIS).kill);
        assert!(!one(k, Vec3::splat(2.0), MASK_DEBRIS).kill);
    }

    #[test]
    fn attractor_pulls_inward() {
        let f = Field::new(
            FieldKind::Attractor { strength: 20.0, softening: 0.5 },
            FieldShape::Sphere { radius: 10.0 },
            Vec3::ZERO,
        );
        let s = one(f, Vec3::new(3.0, 0.0, 0.0), MASK_DEBRIS);
        assert!(s.accel.x < 0.0);
    }

    #[test]
    fn validation_rejects_nonsense() {
        let mut f = Field::new(FieldKind::Kill, FieldShape::Sphere { radius: -1.0 }, Vec3::ZERO);
        assert!(f.validate().is_err());
        f.shape = FieldShape::Sphere { radius: 1.0 };
        f.position = [f32::NAN, 0.0, 0.0];
        assert!(f.validate().is_err());
    }
}
