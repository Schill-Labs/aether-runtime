//! Multi-bone Look-At / Aim IK solver with hierarchical distribution, angular limits,
//! critically damped rotational springs, and optional deterministic eye saccades.
//!
//! Architecture follows AAA gaze pipelines (Unreal Control Rig Aim, Decima/Frostbite
//! gaze hierarchy):
//! - Serial torso/neck/head chain with proportional angular share distribution and
//!   automatic limit-overflow cascade (when spine hits its yaw/pitch clamp, neck, head,
//!   and eyes automatically absorb the remaining angular deficit).
//! - Parallel eye bones with individual convergence (vergence) from each eyeball origin.
//! - Roll-free spherical yaw/pitch projection in each bone's local `(aim, up)` basis.
//! - Per-bone analytical critically damped rotational springs (`QuatSpring`) so heavy
//!   proximal bones (spine) lead-follow smoothly behind snappy distal bones (head, eyes)
//!   with zero overshoot.
//! - Optional binocular-coupled deterministic eye saccades + micro-tremor via fixed-seed PRNG.

use crate::error::{codes, IkError, IkResult};
use crate::math::{
    any_orthogonal, sanitize_f32, sanitize_quat, slerp_shortest, DeterministicRng, QuatSpring,
    ScalarSpring, EPS_LEN_SQ,
};
use crate::skeleton::{IkSkeleton, Pose, Transform, WorldPose};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

/// Per-bone angular limits in the bone's local aim/up frame.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LookAtLimits {
    /// Symmetric horizontal yaw limit (`[-max_yaw_rad, +max_yaw_rad]`).
    pub max_yaw_rad: f32,
    /// Upward pitch limit (`[0, max_pitch_up_rad]`).
    pub max_pitch_up_rad: f32,
    /// Downward pitch limit (`[0, max_pitch_down_rad]`).
    pub max_pitch_down_rad: f32,
}

impl Default for LookAtLimits {
    fn default() -> Self {
        Self::from_degrees(45.0, 30.0, 35.0)
    }
}

impl LookAtLimits {
    pub fn from_degrees(max_yaw_deg: f32, max_pitch_up_deg: f32, max_pitch_down_deg: f32) -> Self {
        Self {
            max_yaw_rad: max_yaw_deg.to_radians(),
            max_pitch_up_rad: max_pitch_up_deg.to_radians(),
            max_pitch_down_rad: max_pitch_down_deg.to_radians(),
        }
    }

    pub fn validate(&self) -> IkResult<()> {
        if !self.max_yaw_rad.is_finite()
            || !(0.0..=PI).contains(&self.max_yaw_rad)
            || !self.max_pitch_up_rad.is_finite()
            || !(0.0..=(PI * 0.5 + 1.0e-4)).contains(&self.max_pitch_up_rad)
            || !self.max_pitch_down_rad.is_finite()
            || !(0.0..=(PI * 0.5 + 1.0e-4)).contains(&self.max_pitch_down_rad)
        {
            return Err(IkError::error(
                codes::INVALID_CONSTRAINT,
                format!("invalid LookAtLimits: {self:?}"),
            ));
        }
        Ok(())
    }
}

/// Configuration of a single bone participating in Look-At / Aim.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LookAtBone {
    /// Joint index in the [`IkSkeleton`].
    pub joint: usize,
    /// Distribution weight (for serial chain bones, shares are normalized across the
    /// remaining suffix so limit overflow cascades distally; for eyes, scales residual tracking).
    pub weight: f32,
    /// Local forward/aim axis in joint rest space (default `+Z` for Aether Y-up +Z-forward).
    pub aim_axis_local: Vec3,
    /// Local up axis in joint rest space (default `+Y`).
    pub up_axis_local: Vec3,
    /// Biomechanical yaw/pitch limits for this bone.
    pub limits: LookAtLimits,
    /// Critically damped spring half-life in seconds (`0.0` = instant/unsmoothed).
    pub half_life_s: f32,
}

impl LookAtBone {
    pub fn new(joint: usize, weight: f32, limits: LookAtLimits, half_life_s: f32) -> Self {
        Self {
            joint,
            weight,
            aim_axis_local: Vec3::Z,
            up_axis_local: Vec3::Y,
            limits,
            half_life_s,
        }
    }

    pub fn with_axes(mut self, aim_axis_local: Vec3, up_axis_local: Vec3) -> Self {
        self.aim_axis_local = aim_axis_local;
        self.up_axis_local = up_axis_local;
        self
    }

    pub fn validate(&self, skeleton_len: usize, span: &str) -> IkResult<()> {
        if self.joint >= skeleton_len {
            return Err(IkError::error(
                codes::JOINT_OUT_OF_RANGE,
                format!(
                    "look-at bone index {} out of range (skeleton len {})",
                    self.joint, skeleton_len
                ),
            )
            .with_span(span));
        }
        if !self.weight.is_finite() || self.weight < 0.0 {
            return Err(IkError::error(
                codes::INVALID_CONFIG,
                format!(
                    "look-at bone weight ({}) must be finite and >= 0",
                    self.weight
                ),
            )
            .with_span(span));
        }
        if !self.half_life_s.is_finite() || self.half_life_s < 0.0 {
            return Err(IkError::error(
                codes::INVALID_CONFIG,
                format!(
                    "look-at half_life_s ({}) must be finite and >= 0",
                    self.half_life_s
                ),
            )
            .with_span(span));
        }
        if !self.aim_axis_local.is_finite()
            || self.aim_axis_local.length_squared() <= EPS_LEN_SQ
            || !self.up_axis_local.is_finite()
            || self.up_axis_local.length_squared() <= EPS_LEN_SQ
        {
            return Err(IkError::error(
                codes::INVALID_LOOK_AT_RIG,
                "look-at aim_axis_local and up_axis_local must be finite and non-zero",
            )
            .with_span(span));
        }
        let a = self.aim_axis_local.normalize();
        let u = self.up_axis_local.normalize();
        if (u - a * u.dot(a)).length_squared() <= EPS_LEN_SQ {
            return Err(IkError::error(
                codes::INVALID_LOOK_AT_RIG,
                "look-at aim_axis_local and up_axis_local must not be collinear",
            )
            .with_span(span));
        }
        self.limits.validate().map_err(|e| e.with_span(span))
    }
}

/// Optional deterministic eye saccade & micro-tremor configuration.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaccadeConfig {
    pub enabled: bool,
    /// Fixed deterministic seed (no wall clock).
    pub seed: u64,
    /// Minimum fixation interval between ballistic eye jumps (seconds).
    pub min_interval_s: f32,
    /// Maximum fixation interval between ballistic eye jumps (seconds).
    pub max_interval_s: f32,
    /// Maximum horizontal saccade jump amplitude (radians).
    pub max_yaw_rad: f32,
    /// Maximum vertical saccade jump amplitude (radians).
    pub max_pitch_rad: f32,
    /// Subtle continuous ocular micro-tremor amplitude (radians).
    pub micro_tremor_rad: f32,
    /// Critically damped half-life of the ballistic saccade motion (seconds, ~0.012s).
    pub saccade_half_life_s: f32,
}

impl Default for SaccadeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            seed: 0xAE74_E201,
            min_interval_s: 0.25,
            max_interval_s: 1.50,
            max_yaw_rad: 3.5_f32.to_radians(),
            max_pitch_rad: 2.2_f32.to_radians(),
            micro_tremor_rad: 0.15_f32.to_radians(),
            saccade_half_life_s: 0.012,
        }
    }
}

impl SaccadeConfig {
    pub fn enabled_with_seed(seed: u64) -> Self {
        Self {
            enabled: true,
            seed,
            ..Self::default()
        }
    }

    pub fn validate(&self) -> IkResult<()> {
        if !self.min_interval_s.is_finite()
            || !self.max_interval_s.is_finite()
            || self.min_interval_s <= 0.0
            || self.min_interval_s > self.max_interval_s
        {
            return Err(IkError::error(
                codes::INVALID_CONFIG,
                "saccade interval bounds must be finite, positive, and min <= max",
            ));
        }
        if !self.max_yaw_rad.is_finite()
            || self.max_yaw_rad < 0.0
            || !self.max_pitch_rad.is_finite()
            || self.max_pitch_rad < 0.0
            || !self.micro_tremor_rad.is_finite()
            || self.micro_tremor_rad < 0.0
            || !self.saccade_half_life_s.is_finite()
            || self.saccade_half_life_s < 0.0
        {
            return Err(IkError::error(
                codes::INVALID_CONFIG,
                "saccade amplitudes and half-life must be finite and non-negative",
            ));
        }
        Ok(())
    }
}

/// Complete multi-bone Look-At / Aim rig definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LookAtConfig {
    /// Proximal-to-distal serial chain (e.g. Spine -> Chest -> Neck -> Head).
    pub chain: Vec<LookAtBone>,
    /// Optional sibling eye bones solved after `chain` with individual vergence.
    pub eyes: Vec<LookAtBone>,
    /// Optional deterministic binocular eye saccades.
    pub saccades: SaccadeConfig,
    /// Maximum angle from character forward beyond which look-at smoothly fades out
    /// (radians, `PI` disables back-angle fadeout).
    pub max_engage_angle_rad: f32,
}

impl LookAtConfig {
    pub fn new(chain: Vec<LookAtBone>, eyes: Vec<LookAtBone>) -> Self {
        Self {
            chain,
            eyes,
            saccades: SaccadeConfig::default(),
            max_engage_angle_rad: PI,
        }
    }

    /// Standard humanoid gaze hierarchy preset (`spine -> chest -> neck -> head + eyes`).
    pub fn humanoid_preset(
        spine: Option<usize>,
        chest: Option<usize>,
        neck: Option<usize>,
        head: usize,
        left_eye: Option<usize>,
        right_eye: Option<usize>,
    ) -> Self {
        let mut chain = Vec::with_capacity(4);
        if let Some(s) = spine {
            chain.push(LookAtBone::new(
                s,
                0.15,
                LookAtLimits::from_degrees(20.0, 15.0, 18.0),
                0.18,
            ));
        }
        if let Some(c) = chest {
            chain.push(LookAtBone::new(
                c,
                0.25,
                LookAtLimits::from_degrees(25.0, 18.0, 22.0),
                0.14,
            ));
        }
        if let Some(n) = neck {
            chain.push(LookAtBone::new(
                n,
                0.25,
                LookAtLimits::from_degrees(30.0, 22.0, 28.0),
                0.09,
            ));
        }
        chain.push(LookAtBone::new(
            head,
            0.35,
            LookAtLimits::from_degrees(50.0, 35.0, 45.0),
            0.06,
        ));
        let mut eyes = Vec::with_capacity(2);
        for eye in [left_eye, right_eye].into_iter().flatten() {
            eyes.push(LookAtBone::new(
                eye,
                1.0,
                LookAtLimits::from_degrees(35.0, 25.0, 30.0),
                0.015,
            ));
        }
        Self::new(chain, eyes)
    }

    pub fn validate(&self, skeleton: &IkSkeleton) -> IkResult<()> {
        if self.chain.is_empty() && self.eyes.is_empty() {
            return Err(IkError::error(
                codes::INVALID_LOOK_AT_RIG,
                "look-at config must have at least one chain or eye bone",
            ));
        }
        for (i, b) in self.chain.iter().enumerate() {
            b.validate(skeleton.len(), &format!("look_at.chain[{i}]"))?;
        }
        for (i, e) in self.eyes.iter().enumerate() {
            e.validate(skeleton.len(), &format!("look_at.eyes[{i}]"))?;
        }
        self.saccades.validate()?;
        if !self.max_engage_angle_rad.is_finite()
            || !(0.0..=PI).contains(&self.max_engage_angle_rad)
        {
            return Err(IkError::error(
                codes::INVALID_CONFIG,
                "max_engage_angle_rad must be finite and in [0, PI]",
            ));
        }
        Ok(())
    }
}

/// Per-frame look-at target specification.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LookAtTarget {
    /// Target focal point in solve space (world space if `root_transform` is character world transform).
    pub world_position: Vec3,
    /// Master look-at weight in `[0.0, 1.0]`. Set to `0.0` to smoothly return to base animation.
    pub weight: f32,
}

impl LookAtTarget {
    pub fn new(world_position: Vec3, weight: f32) -> Self {
        Self {
            world_position,
            weight,
        }
    }
}

/// Per-bone telemetry from a Look-At solve.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LookAtBoneReport {
    pub joint: usize,
    pub yaw_rad: f32,
    pub pitch_rad: f32,
    pub clamped: bool,
    pub remaining_angle_rad: f32,
}

/// Telemetry returned by [`LookAtSolver::solve`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LookAtSolveReport {
    pub chain_reports: Vec<LookAtBoneReport>,
    pub eye_reports: Vec<LookAtBoneReport>,
    pub saccade_yaw_rad: f32,
    pub saccade_pitch_rad: f32,
    pub final_aim_error_rad: f32,
}

#[derive(Clone, Debug)]
struct SaccadeState {
    rng: DeterministicRng,
    time_to_next_s: f32,
    elapsed_s: f32,
    target_yaw: f32,
    target_pitch: f32,
    yaw_spring: ScalarSpring,
    pitch_spring: ScalarSpring,
}

impl SaccadeState {
    fn new(cfg: SaccadeConfig) -> Self {
        let mut rng = DeterministicRng::new(cfg.seed);
        let first_interval = rng.range_f32(cfg.min_interval_s, cfg.max_interval_s);
        Self {
            rng,
            time_to_next_s: first_interval,
            elapsed_s: 0.0,
            target_yaw: 0.0,
            target_pitch: 0.0,
            yaw_spring: ScalarSpring::new(0.0),
            pitch_spring: ScalarSpring::new(0.0),
        }
    }

    fn step(&mut self, cfg: SaccadeConfig, dt: f32) -> (f32, f32) {
        if !cfg.enabled {
            self.yaw_spring.reset(0.0);
            self.pitch_spring.reset(0.0);
            return (0.0, 0.0);
        }
        let safe_dt = sanitize_f32(dt, 0.0).max(0.0);
        self.elapsed_s += safe_dt;
        self.time_to_next_s -= safe_dt;
        if self.time_to_next_s <= 0.0 {
            self.target_yaw = self.rng.range_f32(-cfg.max_yaw_rad, cfg.max_yaw_rad);
            self.target_pitch = self.rng.range_f32(-cfg.max_pitch_rad, cfg.max_pitch_rad);
            self.time_to_next_s = self.rng.range_f32(cfg.min_interval_s, cfg.max_interval_s);
        }
        let y = self
            .yaw_spring
            .step(self.target_yaw, safe_dt, cfg.saccade_half_life_s);
        let p = self
            .pitch_spring
            .step(self.target_pitch, safe_dt, cfg.saccade_half_life_s);
        let tremor_y = (self.elapsed_s * TAU * 7.3).sin() * cfg.micro_tremor_rad;
        let tremor_p = (self.elapsed_s * TAU * 11.1 + 1.2).cos() * cfg.micro_tremor_rad;
        (y + tremor_y, p + tremor_p)
    }
}

/// Stateful multi-bone Look-At / Aim solver holding critically damped springs and saccade state.
#[derive(Clone, Debug)]
pub struct LookAtSolver {
    config: LookAtConfig,
    chain_springs: Vec<QuatSpring>,
    eye_springs: Vec<QuatSpring>,
    saccade_state: SaccadeState,
}

impl LookAtSolver {
    pub fn new(skeleton: &IkSkeleton, config: LookAtConfig) -> IkResult<Self> {
        config.validate(skeleton)?;
        let chain_springs = vec![QuatSpring::identity(); config.chain.len()];
        let eye_springs = vec![QuatSpring::identity(); config.eyes.len()];
        let saccade_state = SaccadeState::new(config.saccades);
        Ok(Self {
            config,
            chain_springs,
            eye_springs,
            saccade_state,
        })
    }

    pub fn config(&self) -> &LookAtConfig {
        &self.config
    }

    /// Reset all rotational springs and re-seed saccade generator deterministically.
    pub fn reset(&mut self) {
        for s in &mut self.chain_springs {
            s.reset(Quat::IDENTITY);
        }
        for s in &mut self.eye_springs {
            s.reset(Quat::IDENTITY);
        }
        self.saccade_state = SaccadeState::new(self.config.saccades);
    }

    /// Evaluate the look-at solver for time step `dt`, mutating `pose` and updating `world`.
    pub fn solve(
        &mut self,
        skeleton: &IkSkeleton,
        pose: &mut Pose,
        world: &mut WorldPose,
        target: LookAtTarget,
        root_transform: Transform,
        dt: f32,
    ) -> IkResult<LookAtSolveReport> {
        skeleton.validate_pose(pose)?;
        if !target.world_position.is_finite() || !target.weight.is_finite() || !dt.is_finite() {
            return Err(IkError::error(
                codes::NON_FINITE_INPUT,
                "look-at solve received non-finite target or dt",
            ));
        }

        let safe_dt = dt.max(0.0);
        let mut master_w = target.weight.clamp(0.0, 1.0);
        world.compute_from_pose_with_root(skeleton, pose, root_transform);

        // Optional engagement fadeout when target sits behind character beyond max_engage_angle_rad.
        if self.config.max_engage_angle_rad < PI - 1.0e-4 && master_w > 0.0 {
            let ref_bone = self
                .config
                .chain
                .first()
                .or_else(|| self.config.eyes.first());
            if let Some(b) = ref_bone {
                let b_pos = world.position(b.joint);
                let b_fwd = (world.rotation(b.joint) * b.aim_axis_local.normalize()).normalize();
                if let Some(to_t) = (target.world_position - b_pos).try_normalize() {
                    let ang = b_fwd.dot(to_t).clamp(-1.0, 1.0).acos();
                    if ang > self.config.max_engage_angle_rad {
                        master_w = 0.0;
                    }
                }
            }
        }

        let (saccade_yaw, saccade_pitch) = self.saccade_state.step(self.config.saccades, safe_dt);

        let mut chain_reports = Vec::with_capacity(self.config.chain.len());
        let mut eye_reports = Vec::with_capacity(self.config.eyes.len());

        // Pass A (Kinematic Target Allocation): compute each serial chain bone's steady-state
        // clamped target delta on a scratch pose so limit overflow cascades distally WITHOUT
        // coupling spring lag across parent/child joints (eliminates hierarchical spring overshoot).
        let chain_len = self.config.chain.len();
        let mut target_deltas = Vec::with_capacity(chain_len);
        let mut base_locals = Vec::with_capacity(chain_len);
        let mut target_meta = Vec::with_capacity(chain_len);

        if chain_len > 0 {
            let mut target_pose = pose.clone();
            let mut target_world = world.clone();
            for i in 0..chain_len {
                let remaining_weight: f32 = self.config.chain[i..]
                    .iter()
                    .map(|b| b.weight.max(0.0))
                    .sum();
                let bone = &self.config.chain[i];
                let share = if remaining_weight > 1.0e-6 {
                    (bone.weight.max(0.0) / remaining_weight).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let base_local = sanitize_quat(target_pose.locals[bone.joint].rotation);
                let (delta, yaw, pitch, clamped) = compute_bone_target_delta(
                    skeleton,
                    &target_pose,
                    &target_world,
                    bone,
                    target.world_position,
                    root_transform,
                    share,
                    master_w,
                    0.0,
                    0.0,
                );
                base_locals.push(base_local);
                target_deltas.push(delta);
                target_meta.push((yaw, pitch, clamped));

                target_pose.locals[bone.joint].rotation = sanitize_quat(base_local * delta);
                target_world.compute_from_pose_with_root(skeleton, &target_pose, root_transform);
            }

            // Pass B (Critically Damped Spring Application): smoothly step each chain bone's
            // rotational spring toward its steady-state target delta, preserving strict limits.
            for i in 0..chain_len {
                let bone = &self.config.chain[i];
                let (desired_yaw, desired_pitch, target_clamped) = target_meta[i];
                let rep = apply_smoothed_look_at_bone(
                    skeleton,
                    pose,
                    world,
                    bone,
                    &mut self.chain_springs[i],
                    base_locals[i],
                    target_deltas[i],
                    desired_yaw,
                    desired_pitch,
                    target_clamped,
                    target.world_position,
                    root_transform,
                    master_w,
                    safe_dt,
                );
                chain_reports.push(rep);
                world.compute_from_pose_with_root(skeleton, pose, root_transform);
            }
        }

        // Pass C (Vestibulo-Ocular Reflex / Sibling Eyes): each eye measures live residual error
        // from its post-head eyeball position for fast vergence + conjugate saccades.
        for (i, eye) in self.config.eyes.iter().enumerate() {
            let share = eye.weight.clamp(0.0, 1.0);
            let base_local = sanitize_quat(pose.locals[eye.joint].rotation);
            let (delta, desired_yaw, desired_pitch, target_clamped) = compute_bone_target_delta(
                skeleton,
                pose,
                world,
                eye,
                target.world_position,
                root_transform,
                share,
                master_w,
                saccade_yaw * master_w,
                saccade_pitch * master_w,
            );
            let rep = apply_smoothed_look_at_bone(
                skeleton,
                pose,
                world,
                eye,
                &mut self.eye_springs[i],
                base_local,
                delta,
                desired_yaw,
                desired_pitch,
                target_clamped,
                target.world_position,
                root_transform,
                master_w,
                safe_dt,
            );
            eye_reports.push(rep);
        }
        if !self.config.eyes.is_empty() {
            world.compute_from_pose_with_root(skeleton, pose, root_transform);
        }

        // Final aim error measured from the most distal active look-at bone (eyes if present, else chain tip).
        let final_aim_error_rad = eye_reports
            .first()
            .or_else(|| chain_reports.last())
            .map_or(0.0, |r| r.remaining_angle_rad);

        Ok(LookAtSolveReport {
            chain_reports,
            eye_reports,
            saccade_yaw_rad: saccade_yaw,
            saccade_pitch_rad: saccade_pitch,
            final_aim_error_rad,
        })
    }
}

/// Compute local basis `(aim, up, right)` orthogonalized from a [`LookAtBone`].
#[inline]
fn bone_aim_basis(bone: &LookAtBone) -> (Vec3, Vec3, Vec3) {
    let f = bone.aim_axis_local.try_normalize().unwrap_or(Vec3::Z);
    let u = (bone.up_axis_local - f * bone.up_axis_local.dot(f))
        .try_normalize()
        .unwrap_or_else(|| any_orthogonal(f));
    let r = u.cross(f).normalize();
    (f, u, r)
}

/// Compute desired local additive delta rotation (relative to base pose) clamped within
/// the bone's rest-pose angular limits.
#[allow(clippy::too_many_arguments)]
fn compute_bone_target_delta(
    skeleton: &IkSkeleton,
    pose: &Pose,
    world: &WorldPose,
    bone: &LookAtBone,
    target_world: Vec3,
    root_transform: Transform,
    share: f32,
    master_weight: f32,
    extra_yaw_rad: f32,
    extra_pitch_rad: f32,
) -> (Quat, f32, f32, bool) {
    let j = bone.joint;
    let (f_local, u_local, r_local) = bone_aim_basis(bone);

    let joint_pos = world.position(j);
    let base_local_rot = sanitize_quat(pose.locals[j].rotation);
    let base_world_rot = world.rotation(j);
    let parent_world_rot = skeleton
        .parent(j)
        .map(|p| world.rotation(p))
        .unwrap_or(sanitize_quat(root_transform.rotation));
    let rest_local_rot = sanitize_quat(skeleton.joints()[j].rest.rotation);
    let rest_world_rot = sanitize_quat(parent_world_rot * rest_local_rot);

    if master_weight <= 1.0e-6 {
        return (Quat::IDENTITY, 0.0, 0.0, false);
    }
    let to_target = target_world - joint_pos;
    let Some(dir_w) = to_target.try_normalize() else {
        return (Quat::IDENTITY, 0.0, 0.0, false);
    };

    let dir_in_base = base_world_rot.conjugate() * dir_w;
    let (raw_yaw, raw_pitch) = dir_to_yaw_pitch(dir_in_base, f_local, u_local, r_local);
    let step_yaw = raw_yaw * share + extra_yaw_rad;
    let step_pitch = raw_pitch * share + extra_pitch_rad;

    let q_step_base = yaw_pitch_quat(u_local, r_local, step_yaw, step_pitch);
    let candidate_world_dir = (base_world_rot * q_step_base * f_local).normalize();

    let candidate_in_rest = rest_world_rot.conjugate() * candidate_world_dir;
    let (rest_yaw, rest_pitch) = dir_to_yaw_pitch(candidate_in_rest, f_local, u_local, r_local);
    let clamped_yaw = rest_yaw.clamp(-bone.limits.max_yaw_rad, bone.limits.max_yaw_rad);
    let clamped_pitch = rest_pitch.clamp(
        -bone.limits.max_pitch_down_rad,
        bone.limits.max_pitch_up_rad,
    );
    let was_clamped =
        (clamped_yaw - rest_yaw).abs() > 1.0e-5 || (clamped_pitch - rest_pitch).abs() > 1.0e-5;

    let q_clamped_rest = yaw_pitch_quat(u_local, r_local, clamped_yaw, clamped_pitch);
    let target_local_rot = sanitize_quat(rest_local_rot * q_clamped_rest);
    let full_delta = sanitize_quat(base_local_rot.conjugate() * target_local_rot);
    let weighted_delta = slerp_shortest(Quat::IDENTITY, full_delta, master_weight);
    (weighted_delta, clamped_yaw, clamped_pitch, was_clamped)
}

#[allow(clippy::too_many_arguments)]
fn apply_smoothed_look_at_bone(
    skeleton: &IkSkeleton,
    pose: &mut Pose,
    world: &WorldPose,
    bone: &LookAtBone,
    spring: &mut QuatSpring,
    base_local_rot: Quat,
    target_delta_local: Quat,
    desired_yaw: f32,
    desired_pitch: f32,
    target_clamped: bool,
    target_world: Vec3,
    root_transform: Transform,
    master_weight: f32,
    dt: f32,
) -> LookAtBoneReport {
    let j = bone.joint;
    let (f_local, u_local, r_local) = bone_aim_basis(bone);
    let joint_pos = world.position(j);
    let parent_world_rot = skeleton
        .parent(j)
        .map(|p| world.rotation(p))
        .unwrap_or(sanitize_quat(root_transform.rotation));
    let rest_local_rot = sanitize_quat(skeleton.joints()[j].rest.rotation);

    // Critically damped rotational spring smoothing.
    let smoothed_delta = if dt > 0.0 {
        spring.step(target_delta_local, dt, bone.half_life_s)
    } else if bone.half_life_s <= 1.0e-5 {
        spring.reset(target_delta_local);
        target_delta_local
    } else {
        spring.value
    };

    // Re-enforce rest-pose angular limits after spring step whenever look-at is actively
    // driving the bone, while preserving untouched base animation when weight == 0 and settled.
    let mut final_local = sanitize_quat(base_local_rot * smoothed_delta);
    let mut post_clamped = false;
    let mut final_yaw = desired_yaw;
    let mut final_pitch = desired_pitch;
    if master_weight > 1.0e-6 || smoothed_delta.angle_between(Quat::IDENTITY) > 1.0e-5 {
        let final_aim_in_rest = (rest_local_rot.conjugate() * final_local) * f_local;
        let (fy, fp) = dir_to_yaw_pitch(final_aim_in_rest, f_local, u_local, r_local);
        let cfy = fy.clamp(-bone.limits.max_yaw_rad, bone.limits.max_yaw_rad);
        let cfp = fp.clamp(
            -bone.limits.max_pitch_down_rad,
            bone.limits.max_pitch_up_rad,
        );
        post_clamped = (cfy - fy).abs() > 1.0e-4 || (cfp - fp).abs() > 1.0e-4;
        if post_clamped {
            final_local =
                sanitize_quat(rest_local_rot * yaw_pitch_quat(u_local, r_local, cfy, cfp));
            final_yaw = cfy;
            final_pitch = cfp;
        }
    }

    pose.locals[j].rotation = final_local;

    let achieved_world_rot = sanitize_quat(parent_world_rot * final_local);
    let achieved_aim_w = (achieved_world_rot * f_local).normalize();
    let remaining_angle_rad = (target_world - joint_pos)
        .try_normalize()
        .map_or(0.0, |d| achieved_aim_w.dot(d).clamp(-1.0, 1.0).acos());

    LookAtBoneReport {
        joint: j,
        yaw_rad: final_yaw,
        pitch_rad: final_pitch,
        clamped: target_clamped || post_clamped,
        remaining_angle_rad,
    }
}

/// Project unit direction `dir` into local `(f, u, r)` frame and extract `(yaw, pitch_up)`.
#[inline]
fn dir_to_yaw_pitch(dir: Vec3, f: Vec3, u: Vec3, r: Vec3) -> (f32, f32) {
    let fc = dir.dot(f);
    let uc = dir.dot(u);
    let rc = dir.dot(r);
    let yaw = rc.atan2(fc);
    let horiz = (fc * fc + rc * rc).sqrt();
    let pitch_up = uc.atan2(horiz);
    (sanitize_f32(yaw, 0.0), sanitize_f32(pitch_up, 0.0))
}

/// Construct roll-free yaw-then-pitch rotation in `(f, u, r)` frame where `r = u x f`.
#[inline]
fn yaw_pitch_quat(u: Vec3, r: Vec3, yaw: f32, pitch_up: f32) -> Quat {
    let q_yaw = Quat::from_axis_angle(u, yaw);
    let q_pitch = Quat::from_axis_angle(r, -pitch_up);
    sanitize_quat(q_yaw * q_pitch)
}
