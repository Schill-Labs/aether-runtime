//! Large-world 64-bit coordinates, camera-relative projection, and floating origin rebasing.
//!
//! Keeps vertex and camera positions precise at 10 km+ from the world origin by performing
//! world-to-camera and world-to-origin subtraction in `f64` before casting to `f32`.

use glam::{DVec3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Double-precision 3D world position in metres.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WorldPos(pub [f64; 3]);

impl WorldPos {
    pub const ZERO: Self = Self([0.0, 0.0, 0.0]);

    #[inline]
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self([x, y, z])
    }

    #[inline]
    pub fn from_dvec3(v: DVec3) -> Self {
        Self([v.x, v.y, v.z])
    }

    #[inline]
    pub fn to_dvec3(self) -> DVec3 {
        DVec3::new(self.0[0], self.0[1], self.0[2])
    }

    #[inline]
    pub fn is_finite(self) -> bool {
        self.0[0].is_finite() && self.0[1].is_finite() && self.0[2].is_finite()
    }

    #[inline]
    pub fn distance_m(self, other: Self) -> f64 {
        (self.to_dvec3() - other.to_dvec3()).length()
    }

    #[inline]
    pub fn horizontal_distance_m(self, other: Self) -> f64 {
        let dx = self.0[0] - other.0[0];
        let dz = self.0[2] - other.0[2];
        (dx * dx + dz * dz).sqrt()
    }

    #[inline]
    pub fn offset(self, delta: DVec3) -> Self {
        Self::from_dvec3(self.to_dvec3() + delta)
    }
}

/// Double-precision world transform.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldTransform {
    pub position: WorldPos,
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

impl Default for WorldTransform {
    fn default() -> Self {
        Self {
            position: WorldPos::ZERO,
            rotation: Quat::IDENTITY.to_array(),
            scale: [1.0, 1.0, 1.0],
        }
    }
}

/// Convert a 64-bit world position into camera-relative 32-bit coordinates (`pos - camera`).
///
/// Subtraction occurs in `f64` so nearby geometry at 10 km+ retains sub-millimetre precision.
#[inline]
pub fn world_to_camera_relative(pos: WorldPos, camera_world: WorldPos) -> Vec3 {
    let rel = pos.to_dvec3() - camera_world.to_dvec3();
    Vec3::new(rel.x as f32, rel.y as f32, rel.z as f32)
}

/// Build a right-handed camera-relative view-projection matrix (eye placed at `(0, 0, 0)`).
///
/// Supports long view distances (`zfar >= 14_000.0` m) with no camera-translation precision loss.
pub fn camera_relative_view_proj(
    forward: DVec3,
    up: DVec3,
    fovy_deg: f32,
    aspect: f32,
    znear: f32,
    zfar: f32,
) -> Mat4 {
    let fwd = if forward.length_squared() > 1e-12 {
        forward.normalize()
    } else {
        DVec3::NEG_Z
    };
    let up_n = if up.length_squared() > 1e-12 {
        up.normalize()
    } else {
        DVec3::Y
    };
    let safe_up = if fwd.cross(up_n).length_squared() < 1e-8 {
        DVec3::X
    } else {
        up_n
    };
    let view = glam::camera::rh::view::look_at_mat4(
        Vec3::ZERO,
        Vec3::new(fwd.x as f32, fwd.y as f32, fwd.z as f32),
        Vec3::new(safe_up.x as f32, safe_up.y as f32, safe_up.z as f32),
    );
    let zn = znear.max(0.05);
    let zf = zfar.max(zn + 1.0);
    let proj = glam::camera::rh::proj::directx::perspective(
        fovy_deg.clamp(1.0, 170.0).to_radians(),
        aspect.max(1e-3),
        zn,
        zf,
    );
    proj * view
}

/// Floating origin manager for subsystems (e.g. physics) that operate in local `f32` space.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OriginRebaser {
    pub origin: [f64; 3],
    pub rebase_threshold_m: f64,
    pub grid_snap_m: f64,
    pub rebase_count: u64,
}

impl Default for OriginRebaser {
    fn default() -> Self {
        Self::new(512.0, 64.0)
    }
}

impl OriginRebaser {
    pub fn new(rebase_threshold_m: f64, grid_snap_m: f64) -> Self {
        Self {
            origin: [0.0, 0.0, 0.0],
            rebase_threshold_m: rebase_threshold_m.max(16.0),
            grid_snap_m: grid_snap_m.max(1.0),
            rebase_count: 0,
        }
    }

    #[inline]
    pub fn origin_pos(&self) -> WorldPos {
        WorldPos(self.origin)
    }

    /// Rebase the floating origin if `focus` has moved farther than `rebase_threshold_m`
    /// horizontally from the current origin. Returns `Some(delta)` when rebased.
    pub fn rebase_if_needed(&mut self, focus: WorldPos) -> Option<DVec3> {
        if !focus.0[0].is_finite() || !focus.0[1].is_finite() || !focus.0[2].is_finite() {
            return None;
        }
        let cur = DVec3::from_array(self.origin);
        let f = focus.to_dvec3();
        let dx = f.x - cur.x;
        let dz = f.z - cur.z;
        if (dx * dx + dz * dz).sqrt() <= self.rebase_threshold_m {
            return None;
        }
        let snap = self.grid_snap_m;
        let next = DVec3::new(
            (f.x / snap).round() * snap,
            0.0,
            (f.z / snap).round() * snap,
        );
        let delta = next - cur;
        if delta.length_squared() < 1e-6 {
            return None;
        }
        self.origin = next.to_array();
        self.rebase_count += 1;
        Some(delta)
    }

    #[inline]
    pub fn world_to_local(&self, pos: WorldPos) -> Vec3 {
        world_to_camera_relative(pos, WorldPos(self.origin))
    }

    #[inline]
    pub fn local_to_world(&self, local: Vec3) -> WorldPos {
        WorldPos([
            self.origin[0] + f64::from(local.x),
            self.origin[1] + f64::from(local.y),
            self.origin[2] + f64::from(local.z),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_world_precision_beats_raw_f32_at_10km() {
        // Place a small 1 cm marker 10 km from the origin with camera 2 m away,
        // and advance the camera smoothly by 0.2 mm steps.
        let marker = WorldPos::new(10_000.0, 1_450.0, 10_000.0);
        let cam_base = WorldPos::new(10_000.0, 1_450.0, 10_002.0);
        let vp = camera_relative_view_proj(DVec3::NEG_Z, DVec3::Y, 60.0, 16.0 / 9.0, 0.1, 14_000.0);

        let step_m = 0.0002_f64; // 0.2 mm
        let mut raw_f32_max_err = 0.0_f64;
        let mut raw_f32_stalled_steps = 0u32;
        let mut cam_rel_max_err = 0.0_f64;
        let mut prev_rel_z = f32::INFINITY;
        let mut prev_raw_z = f32::INFINITY;

        for i in 0..40 {
            let cam = WorldPos::new(cam_base.0[0], cam_base.0[1], cam_base.0[2] - i as f64 * step_m);
            let true_rel_z = marker.0[2] - cam.0[2];

            // Naive f32 world subtraction (what breaks at 10 km).
            let raw_rel_z = (marker.0[2] as f32) - (cam.0[2] as f32);
            raw_f32_max_err = raw_f32_max_err.max((f64::from(raw_rel_z) - true_rel_z).abs());
            if i > 0 && (raw_rel_z - prev_raw_z).abs() < 1e-9 {
                raw_f32_stalled_steps += 1;
            }
            prev_raw_z = raw_rel_z;

            // Camera-relative f64 -> f32.
            let rel = world_to_camera_relative(marker, cam);
            let err = (f64::from(rel.z) - true_rel_z).abs();
            cam_rel_max_err = cam_rel_max_err.max(err);
            if i > 0 {
                assert!(
                    rel.z > prev_rel_z,
                    "camera-relative Z must move monotonically without quantization stalls at step {i}"
                );
            }
            prev_rel_z = rel.z;

            // Verify projected clip coordinates remain finite and centered.
            let clip = vp * rel.extend(1.0);
            assert!(clip.w > 0.0 && clip.is_finite());
            let ndc = clip.truncate() / clip.w;
            assert!(ndc.x.abs() < 1e-5 && ndc.y.abs() < 1e-5);
        }

        // Prove the test can fail on naive f32: ULP at 10,000.0_f32 is ~0.977 mm, causing stalls & >0.25 mm error.
        assert!(
            raw_f32_max_err > 0.00025 && raw_f32_stalled_steps >= 10,
            "expected naive f32 to suffer quantization jitter at 10 km (err={raw_f32_max_err}, stalls={raw_f32_stalled_steps})"
        );
        // Camera-relative f64 stays well under 0.1 mm (< 1e-4 m).
        assert!(
            cam_rel_max_err < 1e-4,
            "camera-relative precision error {cam_rel_max_err} exceeded 0.1 mm at 10 km"
        );
    }

    #[test]
    fn origin_rebaser_snaps_and_round_trips_at_10km() {
        let mut rebaser = OriginRebaser::new(512.0, 64.0);
        let far = WorldPos::new(10_012.345, 1_450.25, -9_987.655);
        let delta = rebaser.rebase_if_needed(far).expect("must rebase past 512 m");
        assert_eq!(rebaser.rebase_count, 1);
        assert!((rebaser.origin[0] % 64.0).abs() < 1e-9);
        assert!((rebaser.origin[2] % 64.0).abs() < 1e-9);
        assert!(delta.length() > 10_000.0);

        let local = rebaser.world_to_local(far);
        assert!(local.x.abs() <= 64.0 && local.z.abs() <= 64.0);
        let back = rebaser.local_to_world(local);
        assert!(back.distance_m(far) < 1e-4);

        // Moving 10 m inside threshold must NOT trigger another rebase.
        assert!(rebaser
            .rebase_if_needed(far.offset(DVec3::new(10.0, 0.0, -5.0)))
            .is_none());
    }

    #[test]
    fn challenger_100km_precision_and_non_finite_focus_rejection() {
        let mut rebaser = OriginRebaser::new(512.0, 64.0);
        // Non-finite focus must NEVER corrupt origin or increment rebase_count.
        assert!(rebaser
            .rebase_if_needed(WorldPos::new(f64::NAN, 0.0, 1000.0))
            .is_none());
        assert!(rebaser
            .rebase_if_needed(WorldPos::new(f64::INFINITY, 0.0, 0.0))
            .is_none());
        assert_eq!(rebaser.rebase_count, 0);
        assert_eq!(rebaser.origin, [0.0, 0.0, 0.0]);

        // At 100 km from origin, camera-relative f64 -> f32 stays sub-millimeter.
        let p = WorldPos::new(100_005.125, 1_234.5, -100_007.875);
        let cam = WorldPos::new(100_005.0, 1_234.5, -100_005.0);
        let rel = world_to_camera_relative(p, cam);
        assert!((f64::from(rel.x) - 0.125).abs() < 1e-5);
        assert!((f64::from(rel.z) - (-2.875)).abs() < 1e-5);

        assert!(rebaser.rebase_if_needed(p).is_some());
        assert_eq!(rebaser.rebase_count, 1);
        let round = rebaser.local_to_world(rebaser.world_to_local(p));
        assert!(round.distance_m(p) < 1e-3);
    }
}
