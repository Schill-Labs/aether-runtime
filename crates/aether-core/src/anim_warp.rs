//! Motion warping (`anim.motion_warping`).
//!
//! A clip marks a window with a notify state named `warp:<name>`. While the window plays and the
//! gameplay side has registered a target for `<name>`, the clip's root motion is rotated and
//! scaled each tick so the remaining motion of the window lands exactly on the target, then the
//! warp is released. The original motion shape (acceleration, easing) is kept because the
//! per-tick step is scaled, not replaced.

use crate::anim_clip::RootXf;
use glam::{Quat, Vec2, Vec3};

pub const WARP_PREFIX: &str = "warp:";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WarpTarget {
    /// World-space point the window should end on.
    pub position: Vec3,
    /// World yaw (radians about +Y) the character should face at the window end.
    pub yaw: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WarpSettings {
    /// Bounds on how much the original horizontal travel may be stretched.
    pub min_scale: f32,
    pub max_scale: f32,
    /// Also warp the vertical component (vaulting, stairs).
    pub warp_vertical: bool,
}

impl Default for WarpSettings {
    fn default() -> Self {
        Self { min_scale: 0.0, max_scale: 4.0, warp_vertical: false }
    }
}

fn yaw_of(q: Quat) -> f32 {
    2.0 * q.y.atan2(q.w)
}

fn wrap_pi(a: f32) -> f32 {
    let t = std::f32::consts::TAU;
    (a + std::f32::consts::PI).rem_euclid(t) - std::f32::consts::PI
}

/// Warp one tick of root motion.
///
/// * `step` - the original motion of this tick (character frame at the tick start);
/// * `remaining` - the original motion from the tick start to the window end;
/// * `frac` - this tick's share of the time left in the window (`0..=1`);
/// * `actor_pos`/`actor_yaw` - the character's world transform at the tick start.
pub fn warped_step(step: RootXf, remaining: RootXf, frac: f32, actor_pos: Vec3, actor_yaw: f32, target: &WarpTarget, s: &WarpSettings) -> RootXf {
    let frac = frac.clamp(0.0, 1.0);
    let to_local = Quat::from_rotation_y(actor_yaw).inverse();
    let want = to_local * (target.position - actor_pos);
    let mut t = step.t;

    let (rem_h, want_h, step_h) = (Vec2::new(remaining.t.x, remaining.t.z), Vec2::new(want.x, want.z), Vec2::new(step.t.x, step.t.z));
    let warped_h = if rem_h.length() > 0.02 {
        let scale = (want_h.length() / rem_h.length()).clamp(s.min_scale, s.max_scale);
        let phi = want_h.y.atan2(want_h.x) - rem_h.y.atan2(rem_h.x);
        let (sn, cs) = phi.sin_cos();
        // plain 2D rotation by phi in (x, z) coordinates
        Vec2::new(step_h.x * cs - step_h.y * sn, step_h.x * sn + step_h.y * cs) * scale
    } else {
        // the clip does not travel here: spread the needed displacement over the window time
        want_h * frac
    };
    t.x = warped_h.x;
    t.z = warped_h.y;
    if s.warp_vertical {
        t.y = if remaining.t.y.abs() > 0.02 { step.t.y * (want.y / remaining.t.y).clamp(s.min_scale, s.max_scale) } else { want.y * frac };
    }

    let mut r = step.r;
    if let Some(ty) = target.yaw {
        let need = wrap_pi(ty - actor_yaw);
        let rem_yaw = yaw_of(remaining.r);
        let step_yaw = yaw_of(step.r);
        let y = if rem_yaw.abs() > 0.02 { step_yaw * need / rem_yaw } else { need * frac };
        r = Quat::from_rotation_y(y);
    }
    RootXf { t, r }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_step_lands_on_target() {
        let step = RootXf { t: Vec3::new(0.0, 0.0, 1.0), r: Quat::IDENTITY };
        let target = WarpTarget { position: Vec3::new(1.0, 0.0, 1.0), yaw: None };
        let out = warped_step(step, step, 1.0, Vec3::ZERO, 0.0, &target, &WarpSettings::default());
        assert!((out.t - Vec3::new(1.0, 0.0, 1.0)).length() < 1.0e-4, "{:?}", out.t);
    }

    #[test]
    fn respects_actor_yaw_and_scale_limits() {
        let step = RootXf { t: Vec3::new(0.0, 0.0, 1.0), r: Quat::IDENTITY };
        let yaw = std::f32::consts::FRAC_PI_2;
        // facing +X: a target 3 m along +X is 3 m straight ahead in the local frame
        let target = WarpTarget { position: Vec3::new(3.0, 0.0, 0.0), yaw: None };
        let out = warped_step(step, step, 1.0, Vec3::ZERO, yaw, &target, &WarpSettings { max_scale: 2.0, ..Default::default() });
        assert!((out.t - Vec3::new(0.0, 0.0, 2.0)).length() < 1.0e-4, "scale clamped: {:?}", out.t);
    }

    #[test]
    fn stationary_window_spreads_displacement_over_time() {
        let none = RootXf::IDENTITY;
        let target = WarpTarget { position: Vec3::new(0.0, 0.0, 2.0), yaw: Some(1.0) };
        let out = warped_step(none, none, 0.25, Vec3::ZERO, 0.0, &target, &WarpSettings::default());
        assert!((out.t.z - 0.5).abs() < 1.0e-5);
        assert!((yaw_of(out.r) - 0.25).abs() < 1.0e-4);
    }
}
