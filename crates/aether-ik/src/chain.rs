//! Multi-bone IK chain solvers: FABRIK and CCD (plus hybrid FABRIK+CCD)
//! for tails, spines, tentacles, and articulated limbs with biomechanical joint constraints.
//!
//! References & AAA practice:
//! - Aristidou & Lasenby (2011, 2016), *FABRIK: A fast, iterative solver for the
//!   Inverse Kinematics problem* with rotational constraint projection in forward passes.
//! - Wang & Chen (1991) / Unreal `AnimNode_CCDIK`, *Cyclic Coordinate Descent* with
//!   per-iteration angular damping and per-bone stiffness weights to eliminate tip scrunching.
//! - Hybrid FABRIK-to-CCD polish used in production rigs when combining fast long-range
//!   convergence with tight hinge/cone limits.

use crate::constraints::JointConstraint;
use crate::error::{codes, IkError, IkResult};
use crate::math::{
    any_orthogonal, sanitize_f32, sanitize_quat, shortest_arc_with_fallback, slerp_shortest,
    EPS_LEN_SQ,
};
use crate::skeleton::{IkSkeleton, Pose, Transform, WorldPose};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

/// Algorithm choice for solving a multi-bone kinematic chain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChainSolverKind {
    /// Forward And Backward Reaching Inverse Kinematics with rotational constraints.
    #[default]
    Fabrik,
    /// Cyclic Coordinate Descent sweeping tip-to-root in local rotation space.
    Ccd,
    /// Fast FABRIK pass followed by constrained CCD polish.
    HybridFabrikCcd,
}

/// Static configuration of a multi-bone kinematic chain (`root -> ... -> tip`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IkChain {
    /// Ordered joint indices from chain root (`joints[0]`) to end-effector tip (`joints[len-1]`).
    pub joints: Vec<usize>,
    /// Optional per-joint rotational constraints (entries correspond to `joints[0..len-1]`;
    /// missing entries default to [`JointConstraint::None`]).
    pub constraints: Vec<JointConstraint>,
    /// Per-joint mobility / inverse stiffness in `(0.0, 1.0]` (`1.0` = full mobility, smaller = stiffer).
    /// Missing entries default to `1.0`.
    pub mobility: Vec<f32>,
    /// Solver algorithm to apply.
    pub solver: ChainSolverKind,
    /// Maximum solver iterations per evaluation.
    pub max_iterations: u32,
    /// Position convergence tolerance in meters.
    pub tolerance: f32,
    /// Maximum rotation step per joint per CCD iteration (radians). Prevents tip scrunching.
    pub ccd_max_step_rad: f32,
}

impl IkChain {
    /// Create an unconstrained chain with sensible AAA defaults.
    pub fn new(joints: Vec<usize>, solver: ChainSolverKind) -> Self {
        let count = joints.len();
        Self {
            joints,
            constraints: vec![JointConstraint::None; count],
            mobility: vec![1.0; count],
            solver,
            max_iterations: 16,
            tolerance: 1.0e-4,
            ccd_max_step_rad: 35.0_f32.to_radians(),
        }
    }

    pub fn with_constraints(mut self, constraints: Vec<JointConstraint>) -> Self {
        self.constraints = constraints;
        self
    }

    pub fn with_mobility(mut self, mobility: Vec<f32>) -> Self {
        self.mobility = mobility;
        self
    }

    pub fn with_max_iterations(mut self, max_iterations: u32) -> Self {
        self.max_iterations = max_iterations;
        self
    }

    pub fn with_tolerance(mut self, tolerance: f32) -> Self {
        self.tolerance = tolerance;
        self
    }

    pub fn with_ccd_max_step_rad(mut self, max_step_rad: f32) -> Self {
        self.ccd_max_step_rad = max_step_rad;
        self
    }

    #[inline]
    pub fn constraint_for(&self, chain_idx: usize) -> JointConstraint {
        self.constraints
            .get(chain_idx)
            .copied()
            .unwrap_or(JointConstraint::None)
    }

    #[inline]
    pub fn mobility_for(&self, chain_idx: usize) -> f32 {
        self.mobility
            .get(chain_idx)
            .copied()
            .map(|m| sanitize_f32(m, 1.0).clamp(0.0, 1.0))
            .unwrap_or(1.0)
    }

    /// Validate chain topology, constraints, and solver parameters against `skeleton`.
    pub fn validate(&self, skeleton: &IkSkeleton) -> IkResult<()> {
        if self.joints.len() < 2 {
            return Err(IkError::error(
                codes::CHAIN_TOO_SHORT,
                format!(
                    "IK chain requires at least 2 joints, got {}",
                    self.joints.len()
                ),
            ));
        }
        let n = skeleton.len();
        for (i, &j) in self.joints.iter().enumerate() {
            if j >= n {
                return Err(IkError::error(
                    codes::JOINT_OUT_OF_RANGE,
                    format!("chain joint[{i}] = {j} out of range (skeleton len {n})"),
                )
                .with_span(format!("chain.joints[{i}]")));
            }
            if self.joints[..i].contains(&j) {
                return Err(IkError::error(
                    codes::CHAIN_INVALID_TOPOLOGY,
                    format!("duplicate joint index {j} in IK chain"),
                )
                .with_span(format!("chain.joints[{i}]")));
            }
            if i > 0 && !skeleton.is_ancestor(self.joints[i - 1], j) {
                return Err(IkError::error(
                    codes::CHAIN_INVALID_TOPOLOGY,
                    format!(
                        "chain joint {} is not a descendant of joint {}",
                        j,
                        self.joints[i - 1]
                    ),
                )
                .with_span(format!("chain.joints[{i}]")));
            }
        }
        for (i, c) in self.constraints.iter().enumerate() {
            c.validate()
                .map_err(|e| e.with_span(format!("chain.constraints[{i}]")))?;
        }
        for (i, &m) in self.mobility.iter().enumerate() {
            if !m.is_finite() || !(0.0..=1.0).contains(&m) {
                return Err(IkError::error(
                    codes::INVALID_CONFIG,
                    format!("chain mobility[{i}] = {m} must be finite and in [0, 1]"),
                ));
            }
        }
        if !self.tolerance.is_finite() || self.tolerance <= 0.0 {
            return Err(IkError::error(
                codes::INVALID_CONFIG,
                format!(
                    "chain tolerance ({}) must be finite and > 0",
                    self.tolerance
                ),
            ));
        }
        if !self.ccd_max_step_rad.is_finite() || self.ccd_max_step_rad <= 0.0 {
            return Err(IkError::error(
                codes::INVALID_CONFIG,
                format!(
                    "ccd_max_step_rad ({}) must be finite and > 0",
                    self.ccd_max_step_rad
                ),
            ));
        }
        Ok(())
    }
}

/// Per-frame target for a multi-bone chain solve.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChainTarget {
    /// Target end-effector position in solve space.
    pub position: Vec3,
    /// Optional end-effector target orientation.
    pub rotation: Option<Quat>,
    /// Optional directional bias to break straight-chain collinearity deterministically.
    pub pole_hint: Option<Vec3>,
    /// Blend weight in `[0.0, 1.0]`.
    pub weight: f32,
}

impl ChainTarget {
    pub fn new(position: Vec3) -> Self {
        Self {
            position,
            rotation: None,
            pole_hint: None,
            weight: 1.0,
        }
    }

    pub fn with_pole_hint(mut self, hint: Vec3) -> Self {
        self.pole_hint = Some(hint);
        self
    }

    pub fn with_rotation(mut self, rotation: Quat) -> Self {
        self.rotation = Some(rotation);
        self
    }

    pub fn with_weight(mut self, weight: f32) -> Self {
        self.weight = weight;
        self
    }
}

/// Telemetry returned by [`solve_chain_ik`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChainSolveReport {
    pub iterations: u32,
    pub target_error: f32,
    pub reached: bool,
    pub total_length: f32,
    pub tip_position: Vec3,
    pub constraints_clamped: u32,
}

/// Solve a multi-bone IK chain using its configured solver (`Fabrik`, `Ccd`, or `HybridFabrikCcd`).
pub fn solve_chain_ik(
    skeleton: &IkSkeleton,
    pose: &mut Pose,
    world: &mut WorldPose,
    chain: &IkChain,
    target: &ChainTarget,
    root_transform: Transform,
) -> IkResult<ChainSolveReport> {
    skeleton.validate_pose(pose)?;
    chain.validate(skeleton)?;
    if !target.position.is_finite() || !target.weight.is_finite() {
        return Err(IkError::error(
            codes::NON_FINITE_INPUT,
            "chain target contains non-finite values",
        ));
    }

    let w = target.weight.clamp(0.0, 1.0);
    world.compute_from_pose_with_root(skeleton, pose, root_transform);

    let k = chain.joints.len();
    let tip_joint = chain.joints[k - 1];
    let total_length: f32 = chain
        .joints
        .windows(2)
        .map(|pair| world.position(pair[0]).distance(world.position(pair[1])))
        .sum();

    if w <= 1.0e-6 {
        let tip_pos = world.position(tip_joint);
        let err = tip_pos.distance(target.position);
        return Ok(ChainSolveReport {
            iterations: 0,
            target_error: err,
            reached: err <= chain.tolerance,
            total_length,
            tip_position: tip_pos,
            constraints_clamped: 0,
        });
    }

    // Save pre-IK rotations for smooth weight blending.
    let pre_rots: Vec<Quat> = chain
        .joints
        .iter()
        .map(|&j| pose.locals[j].rotation)
        .collect();

    let mut report = match chain.solver {
        ChainSolverKind::Fabrik => solve_fabrik_internal(
            skeleton,
            pose,
            world,
            chain,
            target,
            root_transform,
            total_length,
        ),
        ChainSolverKind::Ccd => solve_ccd_internal(
            skeleton,
            pose,
            world,
            chain,
            target,
            root_transform,
            total_length,
        ),
        ChainSolverKind::HybridFabrikCcd => {
            let fabrik_iters = (chain.max_iterations / 2).max(1);
            let mut fabrik_chain = chain.clone();
            fabrik_chain.max_iterations = fabrik_iters;
            let r1 = solve_fabrik_internal(
                skeleton,
                pose,
                world,
                &fabrik_chain,
                target,
                root_transform,
                total_length,
            );
            if r1.reached {
                r1
            } else {
                let mut ccd_chain = chain.clone();
                ccd_chain.max_iterations =
                    chain.max_iterations.saturating_sub(r1.iterations).max(1);
                let mut r2 = solve_ccd_internal(
                    skeleton,
                    pose,
                    world,
                    &ccd_chain,
                    target,
                    root_transform,
                    total_length,
                );
                r2.iterations += r1.iterations;
                r2.constraints_clamped += r1.constraints_clamped;
                r2
            }
        }
    };

    // Optional tip rotation match.
    if let Some(target_rot) = target.rotation {
        let tip_local = world.world_to_local_rotation(
            skeleton,
            tip_joint,
            sanitize_quat(target_rot),
            root_transform.rotation,
        );
        let rest_tip = skeleton.joints()[tip_joint].rest.rotation;
        let (clamped_tip, clamped) = chain.constraint_for(k - 1).clamp(rest_tip, tip_local);
        if clamped {
            report.constraints_clamped += 1;
        }
        pose.locals[tip_joint].rotation = clamped_tip;
    }

    // Blend solved local rotations with pre-IK rotations by `w`.
    if w < 1.0 - 1.0e-6 {
        for (idx, &j) in chain.joints.iter().enumerate() {
            pose.locals[j].rotation = slerp_shortest(pre_rots[idx], pose.locals[j].rotation, w);
        }
    }

    world.compute_from_pose_with_root(skeleton, pose, root_transform);
    let final_tip = world.position(tip_joint);
    report.tip_position = final_tip;
    report.target_error = final_tip.distance(target.position);
    report.reached = report.target_error <= chain.tolerance;
    Ok(report)
}

/// Constrained FABRIK solver operating in position space for backward passes and
/// exact constrained forward-kinematics rotation space during forward passes.
fn solve_fabrik_internal(
    skeleton: &IkSkeleton,
    pose: &mut Pose,
    world: &mut WorldPose,
    chain: &IkChain,
    target: &ChainTarget,
    root_transform: Transform,
    total_length: f32,
) -> ChainSolveReport {
    let k = chain.joints.len();
    let max_iters = chain.max_iterations.max(1);
    let tol = chain.tolerance.max(1.0e-6);

    let root_pos = world.position(chain.joints[0]);
    let mut pts: Vec<Vec3> = chain.joints.iter().map(|&j| world.position(j)).collect();
    let mut lengths: Vec<f32> = Vec::with_capacity(k - 1);
    let mut local_bone_dirs: Vec<Vec3> = Vec::with_capacity(k - 1);
    for i in 0..(k - 1) {
        let seg = pts[i + 1] - pts[i];
        let len = seg.length().max(1.0e-5);
        lengths.push(len);
        let inv_r = world.rotation(chain.joints[i]).conjugate();
        local_bone_dirs.push((inv_r * (seg / len)).normalize());
    }

    let has_constraints =
        (0..(k - 1)).any(|i| !matches!(chain.constraint_for(i), JointConstraint::None));

    // Break collinearity deterministically when a straight chain pulls back toward an interior target.
    let to_target = target.position - root_pos;
    let dist_to_target = to_target.length();
    if dist_to_target < total_length - tol && k >= 3 {
        let line_dir = to_target
            .try_normalize()
            .unwrap_or_else(|| (pts[k - 1] - root_pos).try_normalize().unwrap_or(Vec3::Y));
        let max_dev = pts
            .iter()
            .skip(1)
            .map(|&p| {
                let d = p - root_pos;
                (d - line_dir * d.dot(line_dir)).length()
            })
            .fold(0.0f32, f32::max);
        if max_dev < 1.0e-4 {
            let nudge_dir = pick_bend_nudge_dir(skeleton, world, chain, target, line_dir);
            let amp = (total_length * 0.05).max(1.0e-2);
            for (i, p) in pts.iter_mut().enumerate().take(k - 1).skip(1) {
                let t = (i as f32) / ((k - 1) as f32);
                *p += nudge_dir * (amp * (t * PI).sin());
            }
        }
    }

    // Track best valid constrained pose across iterations for monotonic behavior near constraint walls.
    let mut best_rots: Vec<Quat> = chain
        .joints
        .iter()
        .map(|&j| pose.locals[j].rotation)
        .collect();
    let mut best_err = pts[k - 1].distance(target.position);
    let mut best_tip = pts[k - 1];
    let mut iterations = 0u32;
    let mut total_clamps = 0u32;

    // Fast path for unconstrained unreachable target: stretch cleanly toward target in 1 pass.
    if !has_constraints && dist_to_target >= total_length - 1.0e-6 {
        let dir = to_target.try_normalize().unwrap_or(Vec3::Y);
        pts[0] = root_pos;
        for i in 0..(k - 1) {
            pts[i + 1] = pts[i] + dir * lengths[i];
        }
        let clamps = apply_fabrik_forward_fk(
            skeleton,
            pose,
            world,
            chain,
            &mut pts,
            &local_bone_dirs,
            root_transform,
            root_pos,
        );
        let tip = world.position(chain.joints[k - 1]);
        let err = tip.distance(target.position);
        return ChainSolveReport {
            iterations: 1,
            target_error: err,
            reached: err <= tol,
            total_length,
            tip_position: tip,
            constraints_clamped: clamps,
        };
    }

    for iter in 0..max_iters {
        iterations = iter + 1;
        if best_err <= tol && iter > 0 {
            break;
        }

        // Backward pass: pin tip to target and pull segments toward root.
        pts[k - 1] = target.position;
        for i in (0..(k - 1)).rev() {
            let diff = pts[i] - pts[i + 1];
            let dir = diff.try_normalize().unwrap_or_else(|| {
                (world.position(chain.joints[i]) - world.position(chain.joints[i + 1]))
                    .try_normalize()
                    .unwrap_or(Vec3::Y)
            });
            pts[i] = pts[i + 1] + dir * lengths[i];
        }

        // Forward pass: pin root and reconstruct exact constrained local rotations via FK.
        let clamps = apply_fabrik_forward_fk(
            skeleton,
            pose,
            world,
            chain,
            &mut pts,
            &local_bone_dirs,
            root_transform,
            root_pos,
        );
        total_clamps += clamps;

        let tip_now = pts[k - 1];
        let err = tip_now.distance(target.position);
        if err < best_err {
            best_err = err;
            best_tip = tip_now;
            for (idx, &j) in chain.joints.iter().enumerate() {
                best_rots[idx] = pose.locals[j].rotation;
            }
        }
        if err <= tol {
            break;
        }
    }

    // Restore the best constrained rotation set found across iterations.
    for (idx, &j) in chain.joints.iter().enumerate() {
        pose.locals[j].rotation = best_rots[idx];
    }
    world.compute_from_pose_with_root(skeleton, pose, root_transform);

    ChainSolveReport {
        iterations,
        target_error: best_err,
        reached: best_err <= tol,
        total_length,
        tip_position: best_tip,
        constraints_clamped: total_clamps,
    }
}

/// Forward pass of FABRIK that converts desired joint positions into constrained local
/// rotations and recomputes exact FK joint positions (`pts`) with preserved bone lengths.
#[allow(clippy::too_many_arguments)]
fn apply_fabrik_forward_fk(
    skeleton: &IkSkeleton,
    pose: &mut Pose,
    world: &mut WorldPose,
    chain: &IkChain,
    pts: &mut [Vec3],
    local_bone_dirs: &[Vec3],
    root_transform: Transform,
    root_pos: Vec3,
) -> u32 {
    let k = chain.joints.len();
    let mut clamps = 0u32;
    pts[0] = root_pos;

    for i in 0..(k - 1) {
        let j_cur = chain.joints[i];
        let j_next = chain.joints[i + 1];

        // Current world transform of joint `i` (updated as earlier joints in chain were solved).
        let cur_pos = world.position(j_cur);
        let cur_rot = world.rotation(j_cur);
        let cur_dir = (cur_rot * local_bone_dirs[i]).normalize();
        let desired_dir = (pts[i + 1] - cur_pos).try_normalize().unwrap_or(cur_dir);

        let fallback_axis =
            constraint_hinge_world_axis(skeleton, world, chain, i, root_transform.rotation);
        let dq_full = shortest_arc_with_fallback(cur_dir, desired_dir, fallback_axis);
        let mob = chain.mobility_for(i);
        let dq = if mob < 1.0 - 1.0e-5 {
            Quat::IDENTITY.slerp(dq_full, mob)
        } else {
            dq_full
        };

        let target_world_rot = sanitize_quat(dq * cur_rot);
        let target_local = world.world_to_local_rotation(
            skeleton,
            j_cur,
            target_world_rot,
            root_transform.rotation,
        );
        let rest_rot = skeleton.joints()[j_cur].rest.rotation;
        let (clamped_local, was_clamped) = chain.constraint_for(i).clamp(rest_rot, target_local);
        if was_clamped {
            clamps += 1;
        }
        pose.locals[j_cur].rotation = clamped_local;

        // Propagate FK along the remaining suffix so joint `j_next` and its children reflect exact lengths.
        world.compute_from_pose_with_root(skeleton, pose, root_transform);
        pts[i + 1] = world.position(j_next);
    }

    clamps
}

/// Cyclic Coordinate Descent (CCD) solver sweeping tip-to-root with per-joint constraints,
/// per-iteration angular damping, and per-bone mobility weights.
fn solve_ccd_internal(
    skeleton: &IkSkeleton,
    pose: &mut Pose,
    world: &mut WorldPose,
    chain: &IkChain,
    target: &ChainTarget,
    root_transform: Transform,
    total_length: f32,
) -> ChainSolveReport {
    let k = chain.joints.len();
    let tip_joint = chain.joints[k - 1];
    let max_iters = chain.max_iterations.max(1);
    let tol = chain.tolerance.max(1.0e-6);
    let max_step = chain.ccd_max_step_rad.clamp(1.0e-3, PI);

    let mut iterations = 0u32;
    let mut clamps = 0u32;

    // Break straight-chain collinear pullback singularity on iteration 0 if needed.
    let root_pos = world.position(chain.joints[0]);
    let to_target = target.position - root_pos;
    if to_target.length() < total_length - tol && k >= 3 {
        let tip_now = world.position(tip_joint);
        let chain_vec = tip_now - root_pos;
        if let (Some(td), Some(cd)) = (to_target.try_normalize(), chain_vec.try_normalize()) {
            if td.dot(cd).abs() > 0.9999 {
                let nudge_dir = pick_bend_nudge_dir(skeleton, world, chain, target, cd);
                let nudge_axis = cd
                    .cross(nudge_dir)
                    .try_normalize()
                    .unwrap_or_else(|| any_orthogonal(cd));
                let mid_idx = (k - 1) / 2;
                let j_mid = chain.joints[mid_idx];
                let dq = Quat::from_axis_angle(nudge_axis, 0.08);
                let new_world = sanitize_quat(dq * world.rotation(j_mid));
                let new_local = world.world_to_local_rotation(
                    skeleton,
                    j_mid,
                    new_world,
                    root_transform.rotation,
                );
                let (clamped, _) = chain
                    .constraint_for(mid_idx)
                    .clamp(skeleton.joints()[j_mid].rest.rotation, new_local);
                pose.locals[j_mid].rotation = clamped;
                world.compute_from_pose_with_root(skeleton, pose, root_transform);
            }
        }
    }

    for iter in 0..max_iters {
        iterations = iter + 1;
        let tip_pos = world.position(tip_joint);
        if tip_pos.distance(target.position) <= tol {
            break;
        }

        let mut max_joint_delta = 0.0f32;
        for i in (0..(k - 1)).rev() {
            let j_cur = chain.joints[i];
            let j_pos = world.position(j_cur);
            let cur_tip = world.position(tip_joint);

            let Some(to_tip) = (cur_tip - j_pos).try_normalize() else {
                continue;
            };
            let Some(to_tgt) = (target.position - j_pos).try_normalize() else {
                continue;
            };

            let fallback_axis =
                constraint_hinge_world_axis(skeleton, world, chain, i, root_transform.rotation);
            let dq_raw = shortest_arc_with_fallback(to_tip, to_tgt, fallback_axis);
            let (axis, raw_angle) = dq_raw.to_axis_angle();
            let mob = chain.mobility_for(i);
            let step_angle = (raw_angle * mob).min(max_step);
            if step_angle < 1.0e-6 {
                continue;
            }
            let dq = Quat::from_axis_angle(axis, step_angle);

            let desired_world = sanitize_quat(dq * world.rotation(j_cur));
            let desired_local = world.world_to_local_rotation(
                skeleton,
                j_cur,
                desired_world,
                root_transform.rotation,
            );
            let rest_rot = skeleton.joints()[j_cur].rest.rotation;
            let (clamped_local, was_clamped) =
                chain.constraint_for(i).clamp(rest_rot, desired_local);
            if was_clamped {
                clamps += 1;
            }
            let delta_ang = pose.locals[j_cur].rotation.angle_between(clamped_local);
            max_joint_delta = max_joint_delta.max(delta_ang);

            pose.locals[j_cur].rotation = clamped_local;
            world.compute_from_pose_with_root(skeleton, pose, root_transform);
        }

        let new_tip = world.position(tip_joint);
        if new_tip.distance(target.position) <= tol || max_joint_delta < 1.0e-5 {
            break;
        }
    }

    let tip_pos = world.position(tip_joint);
    let err = tip_pos.distance(target.position);
    ChainSolveReport {
        iterations,
        target_error: err,
        reached: err <= tol,
        total_length,
        tip_position: tip_pos,
        constraints_clamped: clamps,
    }
}

/// Transform a hinge constraint's local axis into world space for anti-parallel fallback.
fn constraint_hinge_world_axis(
    skeleton: &IkSkeleton,
    world: &WorldPose,
    chain: &IkChain,
    chain_idx: usize,
    root_rot: Quat,
) -> Option<Vec3> {
    if let JointConstraint::Hinge { axis, .. } = chain.constraint_for(chain_idx) {
        let j = chain.joints[chain_idx];
        let parent_rot = match skeleton.parent(j) {
            Some(p) => world.rotation(p),
            None => sanitize_quat(root_rot),
        };
        let rest_world = parent_rot * skeleton.joints()[j].rest.rotation;
        (rest_world * axis).try_normalize()
    } else {
        None
    }
}

/// Choose a deterministic bend direction orthogonal to `line_dir` to break collinearity,
/// respecting pole hint and hinge constraints if present.
fn pick_bend_nudge_dir(
    skeleton: &IkSkeleton,
    world: &WorldPose,
    chain: &IkChain,
    target: &ChainTarget,
    line_dir: Vec3,
) -> Vec3 {
    if let Some(hint) = target.pole_hint {
        let proj = hint - line_dir * hint.dot(line_dir);
        if proj.length_squared() > EPS_LEN_SQ {
            return proj.normalize();
        }
    }
    // Check if any joint in the chain has a hinge axis; bend strictly inside that hinge plane!
    for (ci, &j) in chain.joints.iter().enumerate() {
        if let JointConstraint::Hinge {
            axis,
            min_angle_rad,
            max_angle_rad,
        } = chain.constraint_for(ci)
        {
            let parent_rot = skeleton
                .parent(j)
                .map(|p| world.rotation(p))
                .unwrap_or(Quat::IDENTITY);
            let world_axis = (parent_rot * skeleton.joints()[j].rest.rotation * axis)
                .try_normalize()
                .unwrap_or(Vec3::X);
            let sign = if max_angle_rad >= -min_angle_rad {
                1.0
            } else {
                -1.0
            };
            let bend = (world_axis * sign).cross(line_dir);
            if bend.length_squared() > EPS_LEN_SQ {
                return bend.normalize();
            }
        }
    }
    any_orthogonal(line_dir)
}
