//! T-pose / A-pose detection and canonical retarget-pose normalization.
//!
//! Matches Unreal Engine 5 IK Retargeter's **Retarget Pose**, Unity Mecanim's **Enforce T-Pose**,
//! and Godot 4's **Silhouette Fixer**: computes a clean reference [`RigPose`] placing arms and legs
//! into a shared canonical T-pose or A-pose without mutating the mesh's bind pose or inverse bind
//! matrices. When both source and target rigs share a normalized retarget pose, cross-retargeting
//! between A-pose (UE5/Blender) and T-pose (Mixamo/VRM/Unity) characters transfers limb angles
//! without constant shoulder/elbow offset drift.

use crate::humanoid::{HumanoidBone, HumanoidMapping};
use crate::math::{angle_between_deg, rotation_arc_safe, sanitize_quat};
use crate::skeleton::{RigPose, RigSkeleton};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Classification of a humanoid skeleton's rest pose silhouette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestPoseKind {
    /// Arms extended approximately horizontally (within ±18° of horizontal).
    TPose,
    /// Arms angled downward between 18° and 65° below horizontal (standard UE5 / Blender A-pose).
    APose,
    /// Arms raised more than 18° above horizontal (star / Y pose).
    ArmsRaised,
    /// Arms hanging nearly vertically downward (> 65° below horizontal).
    ArmsDown,
    /// Left and right arm elevation angles differ significantly (> 15°).
    Asymmetric,
    /// Insufficient mapped arm bones or degenerate zero-length limbs.
    #[default]
    Unknown,
}

/// Quantitative analysis of a humanoid skeleton's rest pose in canonical space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RestPoseAnalysis {
    pub kind: RestPoseKind,
    /// Left upper-arm angle below horizontal in degrees (`0°` = T-pose, `+45°` = 45° A-pose, negative = raised).
    pub left_arm_angle_deg: f32,
    /// Right upper-arm angle below horizontal in degrees (`0°` = T-pose, `+45°` = 45° A-pose).
    pub right_arm_angle_deg: f32,
    /// Left elbow bend angle in degrees (`0°` = straight arm).
    pub left_forearm_bend_deg: f32,
    /// Right elbow bend angle in degrees (`0°` = straight arm).
    pub right_forearm_bend_deg: f32,
    /// Left thigh outward splay angle away from straight vertical `-Y` in degrees.
    pub left_leg_splay_deg: f32,
    /// Right thigh outward splay angle away from straight vertical `-Y` in degrees.
    pub right_leg_splay_deg: f32,
    /// Left knee bend angle in degrees (`0°` = straight leg).
    pub left_knee_bend_deg: f32,
    /// Right knee bend angle in degrees (`0°` = straight leg).
    pub right_knee_bend_deg: f32,
    /// Deviation of the hips->head torso axis from canonical `+Y` in degrees.
    pub spine_lean_deg: f32,
    /// Estimated horizontal facing unit vector in canonical space.
    pub facing_direction_canonical: Vec3,
    /// Classification confidence (`0.0..=1.0`).
    pub confidence: f32,
}

/// Target canonical pose for [`normalize_to_pose`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetRestPose {
    /// Arms straight horizontal laterally (`0°`), elbows straight, legs vertical (`-Y`), knees straight.
    #[default]
    CanonicalTPose,
    /// Arms straight downward at `arm_down_deg` below horizontal (e.g. `45.0` for UE5 A-pose), legs vertical.
    CanonicalAPose { arm_down_deg: f32 },
}

/// Output of [`normalize_to_pose`].
#[derive(Clone, Debug, PartialEq)]
pub struct NormalizedPoseResult {
    /// Normalized local joint transforms (use as the skeleton's retarget reference pose).
    pub pose: RigPose,
    /// Per-joint canonical world-space delta rotation applied relative to the raw rest pose.
    pub delta_world_rotations: Vec<Quat>,
    /// Target silhouette that was enforced.
    pub target: TargetRestPose,
    /// Maximum residual arm direction error in degrees after normalization.
    pub residual_arm_error_deg: f32,
    /// Analysis of the normalized output pose.
    pub after_analysis: RestPoseAnalysis,
}

/// Analyze the rest pose of `skeleton` (or any supplied `pose`) in canonical space.
pub fn analyze_pose(
    skeleton: &RigSkeleton,
    mapping: &HumanoidMapping,
    pose: &RigPose,
) -> RestPoseAnalysis {
    let canon_pos = skeleton.compute_canonical_world_positions(pose);
    let pos = |b: HumanoidBone| mapping.get(b).and_then(|i| canon_pos.get(i).copied());

    let (Some(lu), Some(ll), Some(ru), Some(rl)) = (
        pos(HumanoidBone::LeftUpperArm),
        pos(HumanoidBone::LeftLowerArm),
        pos(HumanoidBone::RightUpperArm),
        pos(HumanoidBone::RightLowerArm),
    ) else {
        return RestPoseAnalysis {
            kind: RestPoseKind::Unknown,
            facing_direction_canonical: Vec3::Z,
            ..Default::default()
        };
    };

    let l_upper_vec = ll - lu;
    let r_upper_vec = rl - ru;
    if l_upper_vec.length_squared() <= 1.0e-8 || r_upper_vec.length_squared() <= 1.0e-8 {
        return RestPoseAnalysis {
            kind: RestPoseKind::Unknown,
            facing_direction_canonical: Vec3::Z,
            ..Default::default()
        };
    }

    let left_arm_angle_deg = arm_depression_angle_deg(l_upper_vec);
    let right_arm_angle_deg = arm_depression_angle_deg(r_upper_vec);

    let left_forearm_bend_deg =
        pos(HumanoidBone::LeftHand).map_or(0.0, |lh| angle_between_deg(l_upper_vec, lh - ll));
    let right_forearm_bend_deg =
        pos(HumanoidBone::RightHand).map_or(0.0, |rh| angle_between_deg(r_upper_vec, rh - rl));

    let (left_leg_splay_deg, left_knee_bend_deg) = match (
        pos(HumanoidBone::LeftUpperLeg),
        pos(HumanoidBone::LeftLowerLeg),
        pos(HumanoidBone::LeftFoot),
    ) {
        (Some(u), Some(l), Some(f)) => {
            let thigh = l - u;
            let shin = f - l;
            (
                angle_between_deg(thigh, Vec3::NEG_Y),
                angle_between_deg(thigh, shin),
            )
        }
        _ => (0.0, 0.0),
    };

    let (right_leg_splay_deg, right_knee_bend_deg) = match (
        pos(HumanoidBone::RightUpperLeg),
        pos(HumanoidBone::RightLowerLeg),
        pos(HumanoidBone::RightFoot),
    ) {
        (Some(u), Some(l), Some(f)) => {
            let thigh = l - u;
            let shin = f - l;
            (
                angle_between_deg(thigh, Vec3::NEG_Y),
                angle_between_deg(thigh, shin),
            )
        }
        _ => (0.0, 0.0),
    };

    let spine_lean_deg = match (pos(HumanoidBone::Hips), pos(HumanoidBone::Head)) {
        (Some(hips), Some(head)) => angle_between_deg(head - hips, Vec3::Y),
        _ => 0.0,
    };

    // Estimate facing direction from foot->toe vectors (preferred) or shoulder cross up.
    let facing_direction_canonical = estimate_facing_direction(mapping, &canon_pos);

    let diff = (left_arm_angle_deg - right_arm_angle_deg).abs();
    let avg = 0.5 * (left_arm_angle_deg + right_arm_angle_deg);

    let kind = if diff > 15.0 {
        RestPoseKind::Asymmetric
    } else if (-18.0..=18.0).contains(&avg) {
        RestPoseKind::TPose
    } else if avg > 18.0 && avg <= 65.0 {
        RestPoseKind::APose
    } else if avg < -18.0 {
        RestPoseKind::ArmsRaised
    } else {
        RestPoseKind::ArmsDown
    };

    let confidence = match kind {
        RestPoseKind::TPose => (1.0 - avg.abs() / 25.0).clamp(0.55, 1.0),
        RestPoseKind::APose => (1.0 - (avg - 42.0).abs() / 35.0).clamp(0.55, 1.0),
        RestPoseKind::Unknown => 0.0,
        _ => 0.75,
    };

    RestPoseAnalysis {
        kind,
        left_arm_angle_deg,
        right_arm_angle_deg,
        left_forearm_bend_deg,
        right_forearm_bend_deg,
        left_leg_splay_deg,
        right_leg_splay_deg,
        left_knee_bend_deg,
        right_knee_bend_deg,
        spine_lean_deg,
        facing_direction_canonical,
        confidence,
    }
}

/// Analyze the skeleton's rest pose in canonical space.
pub fn analyze_rest_pose(skeleton: &RigSkeleton, mapping: &HumanoidMapping) -> RestPoseAnalysis {
    analyze_pose(skeleton, mapping, &skeleton.rest_pose())
}

/// Compute a normalized retarget reference pose placing `skeleton` into `target`
/// (`CanonicalTPose` or `CanonicalAPose`).
///
/// The returned [`NormalizedPoseResult::pose`] adjusts limb joint local rotations top-down so
/// upper arms, forearms, thighs, and shins align cleanly with canonical limb directions while
/// preserving bone lengths, twist/finger children, and the original mesh bind matrices.
pub fn normalize_to_pose(
    skeleton: &RigSkeleton,
    mapping: &HumanoidMapping,
    target: TargetRestPose,
) -> NormalizedPoseResult {
    let raw_rest = skeleton.rest_pose();
    let mut pose = raw_rest.clone();

    let raw_canon_rots = skeleton.compute_canonical_world_rotations(&raw_rest);
    let raw_canon_pos = skeleton.compute_canonical_world_positions(&raw_rest);

    // Determine lateral left sign (+X in standard RH Y-up +Z-fwd, or -X in viewer-left rigs like MetaHuman).
    let left_x_sign = infer_arm_left_sign(mapping, &raw_canon_pos);

    let arm_down_rad = match target {
        TargetRestPose::CanonicalTPose => 0.0f32,
        TargetRestPose::CanonicalAPose { arm_down_deg } => {
            arm_down_deg.clamp(-60.0, 80.0).to_radians()
        }
    };

    let left_arm_dir =
        Vec3::new(left_x_sign * arm_down_rad.cos(), -arm_down_rad.sin(), 0.0).normalize();
    let right_arm_dir =
        Vec3::new(-left_x_sign * arm_down_rad.cos(), -arm_down_rad.sin(), 0.0).normalize();

    // Align limbs top-down (parent before child so FK updates cleanly at each step).
    let alignments: &[(HumanoidBone, HumanoidBone, Vec3)] = &[
        (
            HumanoidBone::LeftUpperArm,
            HumanoidBone::LeftLowerArm,
            left_arm_dir,
        ),
        (
            HumanoidBone::LeftLowerArm,
            HumanoidBone::LeftHand,
            left_arm_dir,
        ),
        (
            HumanoidBone::RightUpperArm,
            HumanoidBone::RightLowerArm,
            right_arm_dir,
        ),
        (
            HumanoidBone::RightLowerArm,
            HumanoidBone::RightHand,
            right_arm_dir,
        ),
        (
            HumanoidBone::LeftUpperLeg,
            HumanoidBone::LeftLowerLeg,
            Vec3::NEG_Y,
        ),
        (
            HumanoidBone::LeftLowerLeg,
            HumanoidBone::LeftFoot,
            Vec3::NEG_Y,
        ),
        (
            HumanoidBone::RightUpperLeg,
            HumanoidBone::RightLowerLeg,
            Vec3::NEG_Y,
        ),
        (
            HumanoidBone::RightLowerLeg,
            HumanoidBone::RightFoot,
            Vec3::NEG_Y,
        ),
    ];

    for &(joint_b, child_b, target_dir_canon) in alignments {
        let (Some(j_idx), Some(c_idx)) = (mapping.get(joint_b), mapping.get(child_b)) else {
            continue;
        };
        let canon_pos = skeleton.compute_canonical_world_positions(&pose);
        let cur_vec = canon_pos[c_idx] - canon_pos[j_idx];
        if cur_vec.length_squared() <= 1.0e-8 {
            continue;
        }
        let dq_canon = rotation_arc_safe(cur_vec, target_dir_canon);
        apply_canonical_world_delta(skeleton, &mut pose, j_idx, dq_canon);
    }

    let after_canon_rots = skeleton.compute_canonical_world_rotations(&pose);
    let delta_world_rotations: Vec<Quat> = after_canon_rots
        .iter()
        .zip(raw_canon_rots.iter())
        .map(|(&after, &before)| sanitize_quat(after * before.conjugate()))
        .collect();

    let after_canon_pos = skeleton.compute_canonical_world_positions(&pose);
    let mut residual_arm_error_deg = 0.0f32;
    for (u_b, l_b, expected) in [
        (
            HumanoidBone::LeftUpperArm,
            HumanoidBone::LeftLowerArm,
            left_arm_dir,
        ),
        (
            HumanoidBone::RightUpperArm,
            HumanoidBone::RightLowerArm,
            right_arm_dir,
        ),
    ] {
        if let (Some(u), Some(l)) = (mapping.get(u_b), mapping.get(l_b)) {
            let v = after_canon_pos[l] - after_canon_pos[u];
            if v.length_squared() > 1.0e-8 {
                residual_arm_error_deg = residual_arm_error_deg.max(angle_between_deg(v, expected));
            }
        }
    }

    let after_analysis = analyze_pose(skeleton, mapping, &pose);

    NormalizedPoseResult {
        pose,
        delta_world_rotations,
        target,
        residual_arm_error_deg,
        after_analysis,
    }
}

/// Apply a canonical world-space delta rotation `dq_canon` onto `joint` in `pose`.
fn apply_canonical_world_delta(
    skeleton: &RigSkeleton,
    pose: &mut RigPose,
    joint: usize,
    dq_canon: Quat,
) {
    let world = skeleton.compute_world_transforms(pose);
    let cur_w_native = world.rotation(joint);
    let dq_native = skeleton.axis.quat_from_canonical(dq_canon);
    let desired_w_native = sanitize_quat(dq_native * cur_w_native);
    let new_local = world.world_to_local_rotation(skeleton, joint, desired_w_native);
    pose.locals[joint].rotation = new_local;
}

/// Depression angle of an arm vector below the horizontal XZ plane (degrees).
/// `0°` = horizontal T-pose, `+45°` = 45° A-pose, `-20°` = raised 20°.
fn arm_depression_angle_deg(v: Vec3) -> f32 {
    let horiz = (v.x * v.x + v.z * v.z).sqrt();
    (-v.y).atan2(horiz.max(1.0e-6)).to_degrees()
}

fn infer_arm_left_sign(mapping: &HumanoidMapping, canon_pos: &[Vec3]) -> f32 {
    if let (Some(l), Some(r)) = (
        mapping.get(HumanoidBone::LeftUpperArm),
        mapping.get(HumanoidBone::RightUpperArm),
    ) {
        let dx = canon_pos[l].x - canon_pos[r].x;
        if dx < -1.0e-4 {
            return -1.0;
        }
        if dx > 1.0e-4 {
            return 1.0;
        }
    }
    1.0
}

fn estimate_facing_direction(mapping: &HumanoidMapping, canon_pos: &[Vec3]) -> Vec3 {
    let pos = |b: HumanoidBone| mapping.get(b).and_then(|i| canon_pos.get(i).copied());
    let mut sum = Vec3::ZERO;
    for (foot_b, toe_b) in [
        (HumanoidBone::LeftFoot, HumanoidBone::LeftToes),
        (HumanoidBone::RightFoot, HumanoidBone::RightToes),
    ] {
        if let (Some(f), Some(t)) = (pos(foot_b), pos(toe_b)) {
            let mut d = t - f;
            d.y = 0.0;
            if let Some(n) = d.try_normalize() {
                sum += n;
            }
        }
    }
    if let Some(n) = sum.try_normalize() {
        return n;
    }
    // Fallback: cross product of shoulder line with +Y (assuming standard RH anatomical left = +X).
    if let (Some(l), Some(r)) = (
        pos(HumanoidBone::LeftUpperArm),
        pos(HumanoidBone::RightUpperArm),
    ) {
        let left_dir = Vec3::new(l.x - r.x, 0.0, l.z - r.z);
        if let Some(n) = left_dir.cross(Vec3::Y).try_normalize() {
            return n;
        }
    }
    Vec3::Z
}
