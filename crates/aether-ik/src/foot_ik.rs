//! Terrain-aware Foot IK solver with abstract ground raycasting, pelvis offset solve,
//! slope-aligned foot orientation, foot planting/locking with smooth blend weights,
//! and stride / overstretch handling.
//!
//! Architecture follows AAA locomotion grounding (Unreal Control Rig Foot IK,
//! Decima / Frostbite terrain adaptation):
//! 1. Probe terrain beneath each foot via [`GroundRaycaster`] (single or multi-ray heel/toe).
//! 2. Evaluate foot locking (animation plant curve OR velocity+height hysteresis) with
//!    overstretch stride release and smooth release catch-up.
//! 3. Solve vertical pelvis offset from the lowest valid grounded foot delta, clamped to
//!    `[-max_pelvis_drop, max_pelvis_raise]` and smoothed with a critically damped spring.
//! 4. Recompute FK with adjusted pelvis, then solve each leg with analytic Two-Bone IK
//!    (pole vector + soft-IK + optional stretch limits).
//! 5. Align ankle orientation to the clamped terrain slope normal, blended smoothly by
//!    ground contact proximity so swinging feet follow base animation cleanly.

use crate::error::{codes, IkError, IkResult};
use crate::math::{
    sanitize_f32, sanitize_quat, sanitize_vec3, slerp_shortest, QuatSpring, ScalarSpring,
    EPS_LEN_SQ,
};
use crate::skeleton::{IkSkeleton, Pose, Transform, WorldPose};
use crate::two_bone::{solve_two_bone_ik, PoleTarget, TwoBoneLimb, TwoBoneTarget};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::FRAC_PI_2;

/// World-space ray cast downward to probe walkable ground beneath a foot.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundRay {
    pub origin: Vec3,
    /// Unit ray direction (typically `Vec3::NEG_Y`).
    pub direction: Vec3,
    /// Maximum trace distance along `direction` in meters.
    pub max_distance: f32,
}

/// Surface intersection returned by [`GroundRaycaster::raycast_ground`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundHit {
    pub point: Vec3,
    /// Unit surface normal pointing upward out of the terrain.
    pub normal: Vec3,
    /// Distance from `ray.origin` to `point`.
    pub distance: f32,
    /// Optional caller-defined surface/material tag (e.g. grass, stone, stairs).
    pub surface_tag: u32,
}

/// Abstract ground-probe trait decoupling Foot IK from any specific physics or terrain backend.
pub trait GroundRaycaster {
    fn raycast_ground(&self, ray: GroundRay) -> Option<GroundHit>;
}

/// Analytical flat horizontal plane at `y = height`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FlatGround {
    pub height: f32,
}

impl GroundRaycaster for FlatGround {
    fn raycast_ground(&self, ray: GroundRay) -> Option<GroundHit> {
        let dir = ray.direction.try_normalize()?;
        if dir.y.abs() <= 1.0e-6 {
            return None;
        }
        let t = (self.height - ray.origin.y) / dir.y;
        if t >= 0.0 && t <= ray.max_distance {
            Some(GroundHit {
                point: ray.origin + dir * t,
                normal: Vec3::Y,
                distance: t,
                surface_tag: 0,
            })
        } else {
            None
        }
    }
}

/// Analytical infinite inclined plane defined by a point and upward normal.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlopedGround {
    pub point: Vec3,
    pub normal: Vec3,
}

impl SlopedGround {
    /// Create a ramp passing through `origin` tilted upward along `+Z` by `pitch_rad`.
    pub fn from_pitch_z(origin: Vec3, pitch_rad: f32) -> Self {
        // Right-handed Y-up: slope rising as +Z increases has normal tilted toward -Z.
        let normal = Vec3::new(0.0, pitch_rad.cos(), -pitch_rad.sin()).normalize();
        Self {
            point: origin,
            normal,
        }
    }

    /// Create a side-slope tilted upward along `+X` by `roll_rad`.
    pub fn from_roll_x(origin: Vec3, roll_rad: f32) -> Self {
        let normal = Vec3::new(-roll_rad.sin(), roll_rad.cos(), 0.0).normalize();
        Self {
            point: origin,
            normal,
        }
    }
}

impl GroundRaycaster for SlopedGround {
    fn raycast_ground(&self, ray: GroundRay) -> Option<GroundHit> {
        let dir = ray.direction.try_normalize()?;
        let n = self.normal.try_normalize()?;
        let denom = dir.dot(n);
        if denom.abs() <= 1.0e-6 {
            return None;
        }
        let t = (self.point - ray.origin).dot(n) / denom;
        if t >= 0.0 && t <= ray.max_distance {
            Some(GroundHit {
                point: ray.origin + dir * t,
                normal: n,
                distance: t,
                surface_tag: 1,
            })
        } else {
            None
        }
    }
}

/// Analytical step terrain (`y = low_y` for `z < step_z`, `y = high_y` for `z >= step_z`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StepGround {
    pub low_y: f32,
    pub high_y: f32,
    pub step_z: f32,
}

impl GroundRaycaster for StepGround {
    fn raycast_ground(&self, ray: GroundRay) -> Option<GroundHit> {
        let dir = ray.direction.try_normalize()?;
        if dir.y.abs() <= 1.0e-6 {
            return None;
        }
        let ground_y = if ray.origin.z >= self.step_z {
            self.high_y
        } else {
            self.low_y
        };
        let t = (ground_y - ray.origin.y) / dir.y;
        if t >= 0.0 && t <= ray.max_distance {
            Some(GroundHit {
                point: ray.origin + dir * t,
                normal: Vec3::Y,
                distance: t,
                surface_tag: 2,
            })
        } else {
            None
        }
    }
}

/// Analytical staircase rising along `+Z` starting at `start_z`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StaircaseGround {
    pub base_y: f32,
    pub start_z: f32,
    pub step_height: f32,
    pub step_depth: f32,
    pub step_count: u32,
}

impl GroundRaycaster for StaircaseGround {
    fn raycast_ground(&self, ray: GroundRay) -> Option<GroundHit> {
        let dir = ray.direction.try_normalize()?;
        if dir.y.abs() <= 1.0e-6 || self.step_depth <= 1.0e-5 {
            return None;
        }
        let ground_y = if ray.origin.z < self.start_z {
            self.base_y
        } else {
            let idx = (((ray.origin.z - self.start_z) / self.step_depth).floor() as u32)
                .min(self.step_count);
            self.base_y + (idx as f32) * self.step_height
        };
        let t = (ground_y - ray.origin.y) / dir.y;
        if t >= 0.0 && t <= ray.max_distance {
            Some(GroundHit {
                point: ray.origin + dir * t,
                normal: Vec3::Y,
                distance: t,
                surface_tag: 3,
            })
        } else {
            None
        }
    }
}

/// Adapter wrapping any closure `Fn(GroundRay) -> Option<GroundHit>` as a [`GroundRaycaster`].
pub struct ClosureRaycaster<F>(pub F);

impl<F> GroundRaycaster for ClosureRaycaster<F>
where
    F: Fn(GroundRay) -> Option<GroundHit>,
{
    fn raycast_ground(&self, ray: GroundRay) -> Option<GroundHit> {
        (self.0)(ray)
    }
}

/// Configuration of a single leg driven by [`FootIkSolver`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootLimbConfig {
    pub name: String,
    /// Two-bone leg topology (`hip -> knee -> ankle`).
    pub limb: TwoBoneLimb,
    /// Optional toe joint index (used for multi-ray footprint probing if available).
    pub toe: Option<usize>,
    /// Vertical distance from sole bottom to ankle joint center in rest pose (meters).
    pub ankle_height: f32,
    /// Optional heel-to-toe footprint length (meters) for multi-point step/slope probing.
    pub foot_length: f32,
    /// Knee pole direction in character model space (e.g. `+Z` for humanoids, `-Z` for reverse-knee mechs).
    pub pole_direction_model: Vec3,
    /// Maximum allowed terrain slope tilt angle applied to the ankle (radians).
    pub max_slope_angle_rad: f32,
    /// Height above ground at which slope orientation alignment fades cleanly to 0 (meters).
    pub slope_fade_height_m: f32,
    /// Enable 3-ray (ankle + toe + heel) terrain probing for stair/ledge stability.
    pub multi_ray_probe: bool,
}

impl FootLimbConfig {
    pub fn humanoid_leg(
        name: impl Into<String>,
        hip: usize,
        knee: usize,
        ankle: usize,
        ankle_height: f32,
    ) -> Self {
        Self {
            name: name.into(),
            limb: TwoBoneLimb::new(hip, knee, ankle).with_soft_ik(0.97),
            toe: None,
            ankle_height,
            foot_length: 0.22,
            pole_direction_model: Vec3::Z,
            max_slope_angle_rad: 45.0_f32.to_radians(),
            slope_fade_height_m: 0.14,
            multi_ray_probe: false,
        }
    }

    pub fn validate(&self, skeleton: &IkSkeleton, span: &str) -> IkResult<()> {
        self.limb
            .validate(skeleton)
            .map_err(|e| e.with_span(format!("{span}.limb")))?;
        if let Some(toe) = self.toe {
            if toe >= skeleton.len() {
                return Err(IkError::error(
                    codes::JOINT_OUT_OF_RANGE,
                    format!("foot toe joint {toe} out of range"),
                )
                .with_span(format!("{span}.toe")));
            }
        }
        if !self.ankle_height.is_finite() || self.ankle_height < 0.0 {
            return Err(IkError::error(
                codes::INVALID_FOOT_RIG,
                format!(
                    "ankle_height ({}) must be finite and >= 0",
                    self.ankle_height
                ),
            )
            .with_span(span));
        }
        if !self.foot_length.is_finite() || self.foot_length < 0.0 {
            return Err(IkError::error(
                codes::INVALID_FOOT_RIG,
                format!("foot_length ({}) must be finite and >= 0", self.foot_length),
            )
            .with_span(span));
        }
        if !self.pole_direction_model.is_finite()
            || self.pole_direction_model.length_squared() <= EPS_LEN_SQ
        {
            return Err(IkError::error(
                codes::INVALID_FOOT_RIG,
                "pole_direction_model must be finite and non-zero",
            )
            .with_span(span));
        }
        if !self.max_slope_angle_rad.is_finite()
            || !(0.0..=FRAC_PI_2).contains(&self.max_slope_angle_rad)
        {
            return Err(IkError::error(
                codes::INVALID_CONSTRAINT,
                format!(
                    "max_slope_angle_rad ({}) must be in [0, PI/2]",
                    self.max_slope_angle_rad
                ),
            )
            .with_span(span));
        }
        if !self.slope_fade_height_m.is_finite() || self.slope_fade_height_m <= 0.0 {
            return Err(IkError::error(
                codes::INVALID_CONFIG,
                "slope_fade_height_m must be finite and > 0",
            )
            .with_span(span));
        }
        Ok(())
    }
}

/// Foot planting, locking, and stride safety tuning.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootLockConfig {
    pub enabled: bool,
    /// Animation plant-curve threshold to engage lock (when `plant_curve` is provided).
    pub lock_curve_threshold: f32,
    /// Animation plant-curve threshold to release lock (hysteresis: `< lock_curve_threshold`).
    pub unlock_curve_threshold: f32,
    /// Heuristic: max height above ground (meters) to engage lock without a plant curve.
    pub lock_height_threshold_m: f32,
    /// Heuristic: height above ground (meters) that releases a heuristic lock.
    pub unlock_height_threshold_m: f32,
    /// Heuristic: max horizontal foot speed (m/s) to engage lock.
    pub lock_speed_threshold_mps: f32,
    /// Heuristic: horizontal foot speed (m/s) that releases lock.
    pub unlock_speed_threshold_mps: f32,
    /// Maximum ratio of full leg reach (`L1 + L2`) a locked foot may stretch before forced unlock.
    pub max_stride_reach_ratio: f32,
    /// Maximum horizontal stride distance (meters) from hip to pinned foot before forced unlock.
    pub max_stride_horizontal_m: f32,
    /// Lock blend-in speed (1/s). Set `0.0` for instant snap on heel-strike.
    pub blend_in_rate: f32,
    /// Lock blend-out speed (1/s) on liftoff so foot releases cleanly without pop.
    pub blend_out_rate: f32,
    /// Max horizontal catch-up speed (m/s) while releasing lock.
    pub release_catchup_speed_mps: f32,
}

impl Default for FootLockConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            lock_curve_threshold: 0.85,
            unlock_curve_threshold: 0.45,
            lock_height_threshold_m: 0.045,
            unlock_height_threshold_m: 0.08,
            lock_speed_threshold_mps: 0.45,
            unlock_speed_threshold_mps: 0.90,
            max_stride_reach_ratio: 0.95,
            max_stride_horizontal_m: 0.85,
            blend_in_rate: 25.0,
            blend_out_rate: 12.0,
            release_catchup_speed_mps: 2.5,
        }
    }
}

/// Complete configuration for [`FootIkSolver`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootIkConfig {
    /// Pelvis / hips joint shifted vertically to accommodate uneven terrain.
    pub pelvis_joint: usize,
    /// Leg chains (2 for biped, 4 for quadruped, etc.).
    pub legs: Vec<FootLimbConfig>,
    /// Maximum downward pelvis drop (meters, positive magnitude).
    pub max_pelvis_drop_m: f32,
    /// Maximum upward pelvis lift (meters, positive magnitude, typically `0.0..0.15`).
    pub max_pelvis_raise_m: f32,
    /// Ray start elevation above character root Y (meters).
    pub ray_start_height_m: f32,
    /// Ray search depth below character root Y (meters).
    pub ray_down_depth_m: f32,
    /// Maximum valid step drop relative to character root considered walkable (prevents cliff dive).
    pub max_valid_drop_m: f32,
    /// Critically damped spring half-life for pelvis vertical smoothing (`0.0` = instant).
    pub pelvis_half_life_s: f32,
    /// Critically damped spring half-life for foot vertical terrain smoothing (`0.0` = instant).
    pub foot_height_half_life_s: f32,
    /// Critically damped spring half-life for foot slope orientation smoothing (`0.0` = instant).
    pub slope_half_life_s: f32,
    /// Foot locking and stride handling parameters.
    pub foot_lock: FootLockConfig,
}

impl FootIkConfig {
    pub fn new(pelvis_joint: usize, legs: Vec<FootLimbConfig>) -> Self {
        Self {
            pelvis_joint,
            legs,
            max_pelvis_drop_m: 0.40,
            max_pelvis_raise_m: 0.10,
            ray_start_height_m: 0.85,
            ray_down_depth_m: 1.0,
            max_valid_drop_m: 0.65,
            pelvis_half_life_s: 0.045,
            foot_height_half_life_s: 0.02,
            slope_half_life_s: 0.035,
            foot_lock: FootLockConfig::default(),
        }
    }

    pub fn validate(&self, skeleton: &IkSkeleton) -> IkResult<()> {
        if self.pelvis_joint >= skeleton.len() {
            return Err(IkError::error(
                codes::JOINT_OUT_OF_RANGE,
                format!(
                    "pelvis_joint {} out of range (skeleton len {})",
                    self.pelvis_joint,
                    skeleton.len()
                ),
            )
            .with_span("foot_ik.pelvis_joint"));
        }
        if self.legs.is_empty() {
            return Err(IkError::error(
                codes::INVALID_FOOT_RIG,
                "foot IK config requires at least one leg",
            ));
        }
        for (i, leg) in self.legs.iter().enumerate() {
            leg.validate(skeleton, &format!("foot_ik.legs[{i}]"))?;
        }
        for (name, val) in [
            ("max_pelvis_drop_m", self.max_pelvis_drop_m),
            ("max_pelvis_raise_m", self.max_pelvis_raise_m),
            ("ray_start_height_m", self.ray_start_height_m),
            ("ray_down_depth_m", self.ray_down_depth_m),
            ("max_valid_drop_m", self.max_valid_drop_m),
            ("pelvis_half_life_s", self.pelvis_half_life_s),
            ("foot_height_half_life_s", self.foot_height_half_life_s),
            ("slope_half_life_s", self.slope_half_life_s),
        ] {
            if !val.is_finite() || val < 0.0 {
                return Err(IkError::error(
                    codes::INVALID_CONFIG,
                    format!("foot_ik.{name} ({val}) must be finite and >= 0"),
                ));
            }
        }
        Ok(())
    }
}

/// Per-foot per-frame runtime input (plant curve + individual weight).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootInput {
    /// Optional authored animation curve indicating foot plant state in `[0.0, 1.0]`.
    /// When `None`, the solver falls back to height + horizontal speed heuristics.
    pub plant_curve: Option<f32>,
    /// Per-leg IK weight in `[0.0, 1.0]`.
    pub ik_weight: f32,
}

impl Default for FootInput {
    fn default() -> Self {
        Self {
            plant_curve: None,
            ik_weight: 1.0,
        }
    }
}

/// Per-frame input to [`FootIkSolver::solve`].
#[derive(Clone, Debug, PartialEq)]
pub struct FootIkInput<'a> {
    /// Whether the character is currently grounded (airborne releases all foot locks and fades IK).
    pub grounded: bool,
    /// Master Foot IK weight in `[0.0, 1.0]`.
    pub weight: f32,
    /// Optional per-leg runtime inputs (missing entries use [`FootInput::default`]).
    pub feet: &'a [FootInput],
}

impl Default for FootIkInput<'static> {
    fn default() -> Self {
        Self {
            grounded: true,
            weight: 1.0,
            feet: &[],
        }
    }
}

/// Per-foot diagnostic output from a [`FootIkSolver::solve`] call.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FootLimbReport {
    pub grounded_hit: bool,
    pub hit_point: Vec3,
    pub hit_normal: Vec3,
    pub locked: bool,
    pub lock_blend: f32,
    pub overstretch_released: bool,
    pub solved_ankle_world: Vec3,
    pub target_ankle_world: Vec3,
    pub target_error: f32,
    pub slope_angle_rad: f32,
}

/// Telemetry returned by [`FootIkSolver::solve`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FootIkReport {
    pub pelvis_offset_y: f32,
    pub locked_count: usize,
    pub limbs: Vec<FootLimbReport>,
}

#[derive(Clone, Debug, Default)]
struct FootRuntimeState {
    locked: bool,
    pinned_world: Vec3,
    lock_blend: f32,
    prev_anim_ankle_w: Option<Vec3>,
    terrain_offset_spring: ScalarSpring,
    slope_spring: QuatSpring,
    initialized: bool,
}

/// Stateful terrain Foot IK solver holding pelvis spring and per-foot lock/slope state.
#[derive(Clone, Debug)]
pub struct FootIkSolver {
    config: FootIkConfig,
    pelvis_spring: ScalarSpring,
    foot_states: Vec<FootRuntimeState>,
}

impl FootIkSolver {
    pub fn new(skeleton: &IkSkeleton, config: FootIkConfig) -> IkResult<Self> {
        config.validate(skeleton)?;
        let foot_states = vec![FootRuntimeState::default(); config.legs.len()];
        Ok(Self {
            config,
            pelvis_spring: ScalarSpring::new(0.0),
            foot_states,
        })
    }

    pub fn config(&self) -> &FootIkConfig {
        &self.config
    }

    /// Reset springs and release all foot locks (call on character teleport or respawn).
    pub fn reset(&mut self) {
        self.pelvis_spring.reset(0.0);
        for st in &mut self.foot_states {
            *st = FootRuntimeState::default();
        }
    }

    /// Solve pelvis offset, foot locking, leg Two-Bone IK, and slope ankle alignment.
    #[allow(clippy::too_many_arguments)]
    pub fn solve(
        &mut self,
        skeleton: &IkSkeleton,
        pose: &mut Pose,
        world: &mut WorldPose,
        raycaster: &dyn GroundRaycaster,
        root_transform: Transform,
        input: &FootIkInput<'_>,
        dt: f32,
    ) -> IkResult<FootIkReport> {
        skeleton.validate_pose(pose)?;
        if !root_transform.is_finite() || !input.weight.is_finite() || !dt.is_finite() {
            return Err(IkError::error(
                codes::NON_FINITE_INPUT,
                "foot IK solve received non-finite root transform, weight, or dt",
            ));
        }

        let safe_dt = dt.max(0.0);
        let master_w = input.weight.clamp(0.0, 1.0);
        let leg_count = self.config.legs.len();

        world.compute_from_pose_with_root(skeleton, pose, root_transform);

        if master_w <= 1.0e-6 {
            // Smoothly decay internal springs toward zero while leaving pose bit-exact untouched.
            self.pelvis_spring
                .step(0.0, safe_dt, self.config.pelvis_half_life_s);
            for st in &mut self.foot_states {
                st.locked = false;
                st.lock_blend = 0.0;
                st.slope_spring
                    .step(Quat::IDENTITY, safe_dt, self.config.slope_half_life_s);
            }
            return Ok(FootIkReport {
                pelvis_offset_y: 0.0,
                locked_count: 0,
                limbs: vec![FootLimbReport::default(); leg_count],
            });
        }

        // If airborne, release all locks and smoothly return pelvis offset to 0.
        if !input.grounded {
            let pelvis_y = self
                .pelvis_spring
                .step(0.0, safe_dt, self.config.pelvis_half_life_s);
            for st in &mut self.foot_states {
                st.locked = false;
                st.lock_blend = 0.0;
                st.prev_anim_ankle_w = None;
                st.slope_spring
                    .step(Quat::IDENTITY, safe_dt, self.config.slope_half_life_s);
            }
            if pelvis_y.abs() > 1.0e-5 {
                apply_pelvis_offset_y(
                    skeleton,
                    pose,
                    world,
                    self.config.pelvis_joint,
                    pelvis_y * master_w,
                    root_transform,
                );
            }
            return Ok(FootIkReport {
                pelvis_offset_y: pelvis_y * master_w,
                locked_count: 0,
                limbs: vec![FootLimbReport::default(); leg_count],
            });
        }

        let root_y = root_transform.translation.y;
        let char_fwd_w = (root_transform.rotation * Vec3::Z)
            .try_normalize()
            .unwrap_or(Vec3::Z);

        // Phase 1: Probe ground and update foot locks for every leg.
        let mut anim_ankles = Vec::with_capacity(leg_count);
        let mut anim_lifts = Vec::with_capacity(leg_count);
        let mut hits: Vec<Option<GroundHit>> = Vec::with_capacity(leg_count);
        let mut overstretch_flags = vec![false; leg_count];
        let mut min_valid_delta = f32::INFINITY;
        let mut any_valid_pelvis_sample = false;

        for (i, overstretch_slot) in overstretch_flags.iter_mut().enumerate().take(leg_count) {
            let leg = &self.config.legs[i];
            let foot_in = input.feet.get(i).copied().unwrap_or_default();
            let hip_w = world.position(leg.limb.root);
            let knee_w = world.position(leg.limb.mid);
            let ankle_w = world.position(leg.limb.tip);
            let leg_reach = hip_w.distance(knee_w) + knee_w.distance(ankle_w);

            let anim_lift = (ankle_w.y - (root_y + leg.ankle_height)).max(0.0);
            anim_ankles.push(ankle_w);
            anim_lifts.push(anim_lift);

            let st = &mut self.foot_states[i];
            let horiz_speed = match st.prev_anim_ankle_w {
                Some(prev) if safe_dt > 1.0e-5 => {
                    let d = ankle_w - prev;
                    Vec3::new(d.x, 0.0, d.z).length() / safe_dt
                }
                _ => 0.0,
            };
            st.prev_anim_ankle_w = Some(ankle_w);

            // Probe ground beneath current animated foot first to know local ground height.
            let initial_hit = probe_foot_ground(
                raycaster,
                ankle_w,
                root_y,
                char_fwd_w,
                leg,
                self.config.ray_start_height_m,
                self.config.ray_down_depth_m,
            );

            // Update foot-locking state machine (curve or velocity+height heuristic + stride safety).
            let lc = self.config.foot_lock;
            let mut overstretched = false;
            if lc.enabled && foot_in.ik_weight > 1.0e-3 {
                let ground_y = initial_hit.map_or(root_y, |h| h.point.y);
                let height_above_ground = ankle_w.y - (ground_y + leg.ankle_height);

                // Check stride / overstretch safety on an active lock.
                if st.locked {
                    let pin_check = Vec3::new(
                        st.pinned_world.x,
                        ground_y + leg.ankle_height,
                        st.pinned_world.z,
                    );
                    let dist_3d = pin_check.distance(hip_w);
                    let horiz_dist =
                        Vec3::new(pin_check.x - hip_w.x, 0.0, pin_check.z - hip_w.z).length();
                    if dist_3d > leg_reach * lc.max_stride_reach_ratio
                        || (lc.max_stride_horizontal_m > 0.0
                            && horiz_dist > lc.max_stride_horizontal_m)
                    {
                        st.locked = false;
                        overstretched = true;
                    }
                }

                if !overstretched {
                    let want_lock = match foot_in.plant_curve {
                        Some(curve) => {
                            let c = sanitize_f32(curve, 0.0).clamp(0.0, 1.0);
                            if st.locked {
                                c > lc.unlock_curve_threshold
                            } else {
                                c >= lc.lock_curve_threshold
                            }
                        }
                        None => {
                            if st.locked {
                                height_above_ground <= lc.unlock_height_threshold_m
                                    && horiz_speed <= lc.unlock_speed_threshold_mps
                            } else {
                                height_above_ground <= lc.lock_height_threshold_m
                                    && horiz_speed <= lc.lock_speed_threshold_mps
                            }
                        }
                    };

                    if want_lock {
                        if !st.locked {
                            st.pinned_world =
                                Vec3::new(ankle_w.x, ground_y + leg.ankle_height, ankle_w.z);
                            st.locked = true;
                            if lc.blend_in_rate <= 0.0 || safe_dt == 0.0 {
                                st.lock_blend = 1.0;
                            }
                        }
                        if lc.blend_in_rate > 0.0 && safe_dt > 0.0 {
                            st.lock_blend = (st.lock_blend + lc.blend_in_rate * safe_dt).min(1.0);
                        } else {
                            st.lock_blend = 1.0;
                        }
                    } else {
                        st.locked = false;
                    }
                }

                if !st.locked && st.lock_blend > 0.0 {
                    // Smooth release with bounded catch-up speed to prevent 1-frame snap.
                    if lc.release_catchup_speed_mps > 0.0 && safe_dt > 0.0 {
                        let diff = Vec3::new(
                            ankle_w.x - st.pinned_world.x,
                            0.0,
                            ankle_w.z - st.pinned_world.z,
                        );
                        let d_len = diff.length();
                        let max_step = lc.release_catchup_speed_mps * safe_dt;
                        if d_len > max_step && d_len > 1.0e-6 {
                            st.pinned_world.x += diff.x * (max_step / d_len);
                            st.pinned_world.z += diff.z * (max_step / d_len);
                        } else {
                            st.pinned_world.x = ankle_w.x;
                            st.pinned_world.z = ankle_w.z;
                        }
                    }
                    let decay = if lc.blend_out_rate > 0.0 && safe_dt > 0.0 {
                        lc.blend_out_rate * safe_dt
                    } else {
                        1.0
                    };
                    st.lock_blend = (st.lock_blend - decay).max(0.0);
                }
            } else {
                st.locked = false;
                st.lock_blend = 0.0;
            }
            *overstretch_slot = overstretched;

            // If locked/blending at a pinned XZ, re-probe terrain directly at the blended XZ!
            let final_hit = if st.lock_blend > 1.0e-3 {
                let blended_xz = ankle_w.lerp(st.pinned_world, st.lock_blend);
                let query_pos = Vec3::new(blended_xz.x, ankle_w.y, blended_xz.z);
                probe_foot_ground(
                    raycaster,
                    query_pos,
                    root_y,
                    char_fwd_w,
                    leg,
                    self.config.ray_start_height_m,
                    self.config.ray_down_depth_m,
                )
                .or(initial_hit)
            } else {
                initial_hit
            };

            if let Some(hit) = final_hit {
                let terrain_delta = hit.point.y - root_y;
                if terrain_delta >= -self.config.max_valid_drop_m {
                    // Only let grounded/near-stance feet drive pelvis height.
                    let stance_relevant = anim_lift < 0.25 || st.lock_blend > 0.1;
                    if stance_relevant {
                        min_valid_delta = min_valid_delta.min(terrain_delta);
                        any_valid_pelvis_sample = true;
                    }
                }
            }
            hits.push(final_hit);
        }

        // Phase 2: Pelvis vertical offset solve with critically damped smoothing.
        let desired_pelvis_y = if any_valid_pelvis_sample {
            min_valid_delta.clamp(
                -self.config.max_pelvis_drop_m,
                self.config.max_pelvis_raise_m,
            )
        } else {
            0.0
        };
        let pelvis_y = if safe_dt > 0.0 {
            self.pelvis_spring
                .step(desired_pelvis_y, safe_dt, self.config.pelvis_half_life_s)
        } else {
            self.pelvis_spring.reset(desired_pelvis_y);
            desired_pelvis_y
        };
        let applied_pelvis_y = pelvis_y * master_w;
        if applied_pelvis_y.abs() > 1.0e-6 {
            apply_pelvis_offset_y(
                skeleton,
                pose,
                world,
                self.config.pelvis_joint,
                applied_pelvis_y,
                root_transform,
            );
        }

        // Phase 3: Per-leg Two-Bone IK + slope normal alignment.
        let mut limb_reports = Vec::with_capacity(leg_count);
        let mut locked_count = 0usize;

        for (i, &overstretch_released) in overstretch_flags.iter().enumerate().take(leg_count) {
            let leg = &self.config.legs[i];
            let foot_in = input.feet.get(i).copied().unwrap_or_default();
            let leg_w = foot_in.ik_weight.clamp(0.0, 1.0) * master_w;
            let st = &mut self.foot_states[i];
            if st.locked {
                locked_count += 1;
            }

            let Some(hit) = hits[i] else {
                st.slope_spring
                    .step(Quat::IDENTITY, safe_dt, self.config.slope_half_life_s);
                limb_reports.push(FootLimbReport {
                    grounded_hit: false,
                    locked: st.locked,
                    lock_blend: st.lock_blend,
                    overstretch_released,
                    solved_ankle_world: world.position(leg.limb.tip),
                    target_ankle_world: anim_ankles[i],
                    ..FootLimbReport::default()
                });
                continue;
            };

            let anim_ankle = anim_ankles[i];
            let anim_lift = anim_lifts[i];
            let raw_terrain_delta = (hit.point.y - root_y).max(-self.config.max_valid_drop_m);
            let smoothed_terrain_delta = if !st.initialized || safe_dt == 0.0 {
                st.terrain_offset_spring.reset(raw_terrain_delta);
                st.initialized = true;
                raw_terrain_delta
            } else {
                st.terrain_offset_spring.step(
                    raw_terrain_delta,
                    safe_dt,
                    self.config.foot_height_half_life_s,
                )
            };

            // Preserve animated swing height above ground while never penetrating the surface.
            let target_ground_y = root_y + smoothed_terrain_delta;
            let target_y = (target_ground_y + leg.ankle_height + anim_lift * (1.0 - st.lock_blend))
                .max(hit.point.y + leg.ankle_height);
            let mut target_w = Vec3::new(anim_ankle.x, target_y, anim_ankle.z);
            if st.lock_blend > 1.0e-3 {
                let pinned = Vec3::new(st.pinned_world.x, target_y, st.pinned_world.z);
                target_w = target_w.lerp(pinned, st.lock_blend);
            }

            // Clamp excessive horizontal stride relative to the current hip if configured.
            if self.config.foot_lock.max_stride_horizontal_m > 0.0 && st.lock_blend > 1.0e-3 {
                let hip_now = world.position(leg.limb.root);
                let horiz = Vec3::new(target_w.x - hip_now.x, 0.0, target_w.z - hip_now.z);
                let h_len = horiz.length();
                if h_len > self.config.foot_lock.max_stride_horizontal_m && h_len > 1.0e-6 {
                    let clamped = horiz * (self.config.foot_lock.max_stride_horizontal_m / h_len);
                    target_w.x = hip_now.x + clamped.x;
                    target_w.z = hip_now.z + clamped.z;
                }
            }

            // World-space knee pole direction rotated from character model space.
            let pole_dir_w = (root_transform.rotation * leg.pole_direction_model.normalize())
                .try_normalize()
                .unwrap_or(Vec3::Z);
            let knee_now = world.position(leg.limb.mid);
            let pole_pos_w = knee_now + pole_dir_w;

            // Compute clamped terrain slope rotation (pure pitch/roll, zero yaw distortion).
            let (clamped_normal, slope_angle_rad) =
                clamp_normal_angle(hit.normal, leg.max_slope_angle_rad);
            let desired_slope_q = Quat::from_rotation_arc(Vec3::Y, clamped_normal);
            let smoothed_slope_q = if safe_dt > 0.0 {
                st.slope_spring
                    .step(desired_slope_q, safe_dt, self.config.slope_half_life_s)
            } else {
                st.slope_spring.reset(desired_slope_q);
                desired_slope_q
            };

            let contact_w =
                (1.0 - (anim_lift / leg.slope_fade_height_m).clamp(0.0, 1.0)).max(st.lock_blend);
            let ankle_rot_w = world.rotation(leg.limb.tip);
            let target_ankle_rot_w = sanitize_quat(
                slerp_shortest(Quat::IDENTITY, smoothed_slope_q, contact_w) * ankle_rot_w,
            );

            let tb_target = TwoBoneTarget::new(target_w, PoleTarget::Position(pole_pos_w))
                .with_rotation(target_ankle_rot_w, contact_w)
                .with_weight(leg_w);

            let solve_rep =
                solve_two_bone_ik(skeleton, pose, world, &leg.limb, &tb_target, root_transform)?;

            limb_reports.push(FootLimbReport {
                grounded_hit: true,
                hit_point: hit.point,
                hit_normal: clamped_normal,
                locked: st.locked,
                lock_blend: st.lock_blend,
                overstretch_released,
                solved_ankle_world: solve_rep.tip_pos,
                target_ankle_world: target_w,
                target_error: solve_rep.target_error,
                slope_angle_rad,
            });
        }

        Ok(FootIkReport {
            pelvis_offset_y: applied_pelvis_y,
            locked_count,
            limbs: limb_reports,
        })
    }
}

/// Probe ground at the ankle (and optionally toe + heel when `multi_ray_probe` is enabled).
fn probe_foot_ground(
    raycaster: &dyn GroundRaycaster,
    ankle_world: Vec3,
    root_y: f32,
    char_fwd_world: Vec3,
    leg: &FootLimbConfig,
    ray_start_height: f32,
    ray_down_depth: f32,
) -> Option<GroundHit> {
    let max_dist = (ray_start_height + ray_down_depth).max(0.05);
    let cast_at = |x: f32, z: f32| {
        raycaster.raycast_ground(GroundRay {
            origin: Vec3::new(x, root_y + ray_start_height, z),
            direction: Vec3::NEG_Y,
            max_distance: max_dist,
        })
    };

    let primary = cast_at(ankle_world.x, ankle_world.z);
    if !leg.multi_ray_probe || leg.foot_length <= 1.0e-3 {
        return primary;
    }

    let fwd_xz = Vec3::new(char_fwd_world.x, 0.0, char_fwd_world.z)
        .try_normalize()
        .unwrap_or(Vec3::Z);
    let toe_pt = ankle_world + fwd_xz * (leg.foot_length * 0.65);
    let heel_pt = ankle_world - fwd_xz * (leg.foot_length * 0.35);
    let toe_hit = cast_at(toe_pt.x, toe_pt.z);
    let heel_hit = cast_at(heel_pt.x, heel_pt.z);

    match (primary, toe_hit, heel_hit) {
        (Some(p), Some(t), Some(h)) => {
            // If toe and heel span a smooth continuous ramp, compute geometric slope normal;
            // if they straddle a sharp vertical step, keep the higher supporting surface normal.
            let span_vec = t.point - h.point;
            let slope_dy = span_vec.y.abs();
            let slope_dxz = Vec3::new(span_vec.x, 0.0, span_vec.z).length().max(1.0e-4);
            let span_angle = (slope_dy / slope_dxz).atan();
            if span_angle <= leg.max_slope_angle_rad + 0.05 {
                let avg_normal = (p.normal + t.normal + h.normal)
                    .try_normalize()
                    .unwrap_or(p.normal);
                Some(GroundHit {
                    point: p.point,
                    normal: avg_normal,
                    distance: p.distance,
                    surface_tag: p.surface_tag,
                })
            } else {
                // Sharp step lip: prefer the higher of primary or toe hit so foot does not clip into riser.
                if t.point.y > p.point.y {
                    Some(GroundHit {
                        point: Vec3::new(ankle_world.x, t.point.y, ankle_world.z),
                        normal: t.normal,
                        distance: (root_y + ray_start_height - t.point.y).max(0.0),
                        surface_tag: t.surface_tag,
                    })
                } else {
                    Some(p)
                }
            }
        }
        (Some(p), _, _) => Some(p),
        (None, Some(t), _) => Some(GroundHit {
            point: Vec3::new(ankle_world.x, t.point.y, ankle_world.z),
            ..t
        }),
        (None, None, Some(h)) => Some(GroundHit {
            point: Vec3::new(ankle_world.x, h.point.y, ankle_world.z),
            ..h
        }),
        (None, None, None) => None,
    }
}

/// Shift `pelvis_joint` along world `+Y` by `delta_y`, accounting for pelvis parent rotation/scale.
fn apply_pelvis_offset_y(
    skeleton: &IkSkeleton,
    pose: &mut Pose,
    world: &mut WorldPose,
    pelvis_joint: usize,
    delta_y: f32,
    root_transform: Transform,
) {
    let parent_tf = match skeleton.parent(pelvis_joint) {
        Some(p) => world.transform(p),
        None => root_transform,
    };
    let cur_pelvis_w = world.position(pelvis_joint);
    let desired_pelvis_w = cur_pelvis_w + Vec3::new(0.0, delta_y, 0.0);
    pose.locals[pelvis_joint].translation = parent_tf.inverse_transform_point(desired_pelvis_w);
    world.compute_from_pose_with_root(skeleton, pose, root_transform);
}

/// Clamp `normal` to sit within `max_angle_rad` of world `+Y`, returning `(clamped_normal, angle_rad)`.
#[inline]
fn clamp_normal_angle(normal: Vec3, max_angle_rad: f32) -> (Vec3, f32) {
    let n = sanitize_vec3(normal, Vec3::Y)
        .try_normalize()
        .unwrap_or(Vec3::Y);
    if n.y <= 0.0 {
        return (Vec3::Y, 0.0);
    }
    let angle = Vec3::Y.dot(n).clamp(-1.0, 1.0).acos();
    let max_a = sanitize_f32(max_angle_rad, FRAC_PI_2).clamp(0.0, FRAC_PI_2);
    if angle <= max_a + 1.0e-6 {
        (n, angle)
    } else if let Some(axis) = Vec3::Y.cross(n).try_normalize() {
        let clamped = (Quat::from_axis_angle(axis, max_a) * Vec3::Y).normalize();
        (clamped, max_a)
    } else {
        (Vec3::Y, 0.0)
    }
}
