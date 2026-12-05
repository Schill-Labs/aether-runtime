//! Analytic Two-Bone Inverse Kinematics solver (arms & legs).
//!
//! Features adopted from AAA animation rigs (Unreal Control Rig `IKTwoBone`,
//! Maya Soft-IK, Frostbite / ozz-animation `IKTwoBoneJob`):
//! - Arbitrary bone local axes (delta-from-current-pose formulation, no hardcoded `-Y` axis)
//! - Pole vector (world position or direction) with collinearity fallback
//! - C1-continuous exponential Soft-IK to prevent knee/elbow hyperextension pop
//! - Optional translation-based stretch limits (`max_stretch_ratio >= 1.0`)
//! - Joint twist handling: bend-plane alignment, explicit pole twist angle, and
//!   swing-twist redistribution onto forearm / upper-arm twist bones
//! - Optional interior bend-angle clamp at the mid joint (knee / elbow)
//! - Smooth weight blending (`0.0..=1.0`) for both position and end-effector rotation

use crate::error::{codes, IkError, IkResult};
use crate::math::{
    any_orthogonal, sanitize_f32, sanitize_quat, sanitize_vec3, shortest_arc_with_fallback,
    signed_twist_angle, slerp_shortest, swing_twist_decomposition, EPS_LEN_SQ,
};
use crate::skeleton::{IkSkeleton, Pose, Transform, WorldPose};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

/// Pole vector specification determining the bend plane of a two-bone limb.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum PoleTarget {
    /// Position in solve space (model space or world space) the mid joint bends toward.
    Position(Vec3),
    /// Unit direction vector in solve space the mid joint bends toward.
    Direction(Vec3),
}

impl Default for PoleTarget {
    fn default() -> Self {
        Self::Direction(Vec3::Z)
    }
}

/// Which limb segment drives a twist bone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TwistSource {
    /// Distribute roll from the upper joint (e.g. `UpperArm` -> `UpperArmTwist`).
    Upper,
    /// Distribute roll from the tip joint (e.g. `Hand` -> `ForearmTwist`).
    Lower,
}

/// Optional twist bone binding to prevent skin collapse ("candy-wrapper" pinching).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TwistBoneBinding {
    /// Joint index of the twist bone in the skeleton.
    pub twist_joint: usize,
    /// Local bone roll axis around which twist is extracted (unit vector).
    pub axis_local: Vec3,
    /// Fraction of roll transferred onto `twist_joint` in `[0.0, 1.0]` (typically `0.5`).
    pub share: f32,
    /// Whether twist is harvested from the upper joint or the tip joint.
    pub source: TwistSource,
}

/// Static rig configuration for a two-bone limb (`root -> mid -> tip`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TwoBoneLimb {
    pub root: usize,
    pub mid: usize,
    pub tip: usize,
    /// Optional hinge axis in `root`'s local space (orthogonal to the bend plane).
    /// When set, the upper bone twists so this hinge axis aligns with the pole plane normal.
    pub hinge_axis_local: Option<Vec3>,
    /// Reach ratio in `(0.1, 1.0]` where exponential Soft-IK damping begins.
    /// Set to `1.0` for exact hard analytic IK, or e.g. `0.97` to soften full extension.
    pub soft_ik_ratio: f32,
    /// Maximum uniform bone length stretch ratio (`1.0` = rigid lengths, `1.15` = up to 15% stretch).
    pub max_stretch_ratio: f32,
    /// Optional interior joint angle limits `(min_rad, max_rad)` in `[0.01, PI]` at the mid joint,
    /// where `PI` is fully straight and smaller angles are deeper bends.
    pub mid_interior_angle_limits: Option<(f32, f32)>,
    /// Optional twist-bone bindings driven after the limb solve.
    pub twist_bones: Vec<TwistBoneBinding>,
}

impl TwoBoneLimb {
    /// Create a rigid, exact analytic two-bone limb (`soft_ik_ratio = 1.0`, `max_stretch_ratio = 1.0`).
    pub fn new(root: usize, mid: usize, tip: usize) -> Self {
        Self {
            root,
            mid,
            tip,
            hinge_axis_local: None,
            soft_ik_ratio: 1.0,
            max_stretch_ratio: 1.0,
            mid_interior_angle_limits: None,
            twist_bones: Vec::new(),
        }
    }

    pub fn with_soft_ik(mut self, ratio: f32) -> Self {
        self.soft_ik_ratio = ratio;
        self
    }

    pub fn with_max_stretch(mut self, max_stretch_ratio: f32) -> Self {
        self.max_stretch_ratio = max_stretch_ratio;
        self
    }

    pub fn with_hinge_axis_local(mut self, axis: Vec3) -> Self {
        self.hinge_axis_local = Some(axis);
        self
    }

    pub fn with_mid_angle_limits(mut self, min_rad: f32, max_rad: f32) -> Self {
        self.mid_interior_angle_limits = Some((min_rad, max_rad));
        self
    }

    /// Validate limb indices, hierarchy linkage, and numeric parameters against `skeleton`.
    pub fn validate(&self, skeleton: &IkSkeleton) -> IkResult<()> {
        let n = skeleton.len();
        for (label, idx) in [("root", self.root), ("mid", self.mid), ("tip", self.tip)] {
            if idx >= n {
                return Err(IkError::error(
                    codes::JOINT_OUT_OF_RANGE,
                    format!("two-bone {label} joint {idx} out of range (skeleton len {n})"),
                )
                .with_span(format!("two_bone.{label}")));
            }
        }
        if self.root == self.mid || self.mid == self.tip || self.root == self.tip {
            return Err(IkError::error(
                codes::CHAIN_INVALID_TOPOLOGY,
                "two-bone limb joints (root, mid, tip) must be distinct",
            ));
        }
        if !skeleton.is_ancestor(self.root, self.mid) || !skeleton.is_ancestor(self.mid, self.tip) {
            return Err(IkError::error(
                codes::CHAIN_INVALID_TOPOLOGY,
                "two-bone limb requires hierarchy order root -> ... -> mid -> ... -> tip",
            ));
        }
        if !self.soft_ik_ratio.is_finite() || self.soft_ik_ratio <= 0.0 || self.soft_ik_ratio > 1.0
        {
            return Err(IkError::error(
                codes::INVALID_CONFIG,
                format!(
                    "soft_ik_ratio ({}) must be finite and in (0, 1]",
                    self.soft_ik_ratio
                ),
            ));
        }
        if !self.max_stretch_ratio.is_finite() || self.max_stretch_ratio < 1.0 {
            return Err(IkError::error(
                codes::INVALID_CONFIG,
                format!(
                    "max_stretch_ratio ({}) must be finite and >= 1.0",
                    self.max_stretch_ratio
                ),
            ));
        }
        if let Some(axis) = self.hinge_axis_local {
            if !axis.is_finite() || axis.length_squared() <= EPS_LEN_SQ {
                return Err(IkError::error(
                    codes::INVALID_CONSTRAINT,
                    "hinge_axis_local must be finite and non-zero",
                ));
            }
        }
        if let Some((min_a, max_a)) = self.mid_interior_angle_limits {
            if !min_a.is_finite()
                || !max_a.is_finite()
                || min_a < 0.0
                || max_a > PI + 1.0e-5
                || min_a > max_a
            {
                return Err(IkError::error(
                    codes::INVALID_CONSTRAINT,
                    format!("invalid mid_interior_angle_limits ({min_a}, {max_a})"),
                ));
            }
        }
        for (i, tb) in self.twist_bones.iter().enumerate() {
            if tb.twist_joint >= n {
                return Err(IkError::error(
                    codes::JOINT_OUT_OF_RANGE,
                    format!("twist bone {} index {} out of range", i, tb.twist_joint),
                ));
            }
            if !tb.axis_local.is_finite() || tb.axis_local.length_squared() <= EPS_LEN_SQ {
                return Err(IkError::error(
                    codes::INVALID_CONSTRAINT,
                    format!("twist bone {i} axis_local must be finite and non-zero"),
                ));
            }
            if !tb.share.is_finite() || !(0.0..=1.0).contains(&tb.share) {
                return Err(IkError::error(
                    codes::INVALID_CONFIG,
                    format!("twist bone {i} share ({}) must be in [0, 1]", tb.share),
                ));
            }
        }
        Ok(())
    }
}

/// Per-frame target parameters for [`solve_two_bone_ik`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TwoBoneTarget {
    /// Target end-effector position in the same space as `root_transform` (model space if `root_transform == IDENTITY`).
    pub position: Vec3,
    /// Pole target governing the knee/elbow bend plane.
    pub pole: PoleTarget,
    /// Optional target end-effector orientation.
    pub rotation: Option<Quat>,
    /// Explicit twist angle (radians) rolling the bend plane around the root-to-target axis.
    pub twist_rad: f32,
    /// Overall IK position blend weight in `[0.0, 1.0]`.
    pub weight: f32,
    /// End-effector rotation match weight in `[0.0, 1.0]` (multiplied by `weight`).
    pub rotation_weight: f32,
}

impl TwoBoneTarget {
    pub fn new(position: Vec3, pole: PoleTarget) -> Self {
        Self {
            position,
            pole,
            rotation: None,
            twist_rad: 0.0,
            weight: 1.0,
            rotation_weight: 1.0,
        }
    }

    pub fn with_rotation(mut self, rotation: Quat, rotation_weight: f32) -> Self {
        self.rotation = Some(rotation);
        self.rotation_weight = rotation_weight;
        self
    }

    pub fn with_twist(mut self, twist_rad: f32) -> Self {
        self.twist_rad = twist_rad;
        self
    }

    pub fn with_weight(mut self, weight: f32) -> Self {
        self.weight = weight;
        self
    }
}

/// Diagnostic telemetry returned from a two-bone analytic IK solve.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TwoBoneSolveReport {
    /// `true` if the target was reached within `1e-3` units after applying stretch/soft limits.
    pub reached: bool,
    /// Final Euclidean distance from the solved tip to `target.position`.
    pub target_error: f32,
    /// Applied bone-length stretch multiplier (`1.0` when rigid / unstretched).
    pub stretch_ratio: f32,
    /// `true` if the soft-IK exponential falloff curve engaged.
    pub soft_ik_active: bool,
    /// Effective upper bone length after stretch.
    pub upper_len: f32,
    /// Effective lower bone length after stretch.
    pub lower_len: f32,
    pub root_pos: Vec3,
    pub mid_pos: Vec3,
    pub tip_pos: Vec3,
}

/// Pure analytic two-bone geometry result (positions + bend plane normal) decoupled from a skeleton.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TwoBoneGeometry {
    pub root_pos: Vec3,
    pub mid_pos: Vec3,
    pub tip_pos: Vec3,
    pub bend_normal: Vec3,
    pub upper_len: f32,
    pub lower_len: f32,
    pub stretch_ratio: f32,
    pub soft_ik_active: bool,
    pub reached: bool,
}

/// Solve the pure analytic 3-point triangle `(root, mid, tip)` with pole vector,
/// soft-IK damping, stretch limits, interior angle limits, and pole twist.
#[allow(clippy::too_many_arguments)]
pub fn solve_two_bone_geometry(
    root: Vec3,
    upper_len: f32,
    lower_len: f32,
    target_pos: Vec3,
    pole: PoleTarget,
    fallback_bend_dir: Option<Vec3>,
    twist_rad: f32,
    soft_ik_ratio: f32,
    max_stretch_ratio: f32,
    mid_interior_angle_limits: Option<(f32, f32)>,
) -> IkResult<TwoBoneGeometry> {
    if !root.is_finite()
        || !target_pos.is_finite()
        || !upper_len.is_finite()
        || !lower_len.is_finite()
    {
        return Err(IkError::error(
            codes::NON_FINITE_INPUT,
            "two-bone solver received non-finite geometry input",
        ));
    }
    if upper_len <= 1.0e-5 || lower_len <= 1.0e-5 {
        return Err(IkError::error(
            codes::DEGENERATE_BONE_LENGTH,
            format!("degenerate bone lengths ({upper_len}, {lower_len})"),
        ));
    }

    let l1 = upper_len;
    let l2 = lower_len;
    let to_target = target_pos - root;
    let raw_dist = to_target.length();

    // Determine unstretched reach interval (incorporating optional knee/elbow interior angle limits).
    let mut min_reach = (l1 - l2).abs() + 1.0e-5;
    let mut max_reach = (l1 + l2) - 1.0e-5;
    if let Some((min_ang, max_ang)) = mid_interior_angle_limits {
        let min_a = sanitize_f32(min_ang, 0.0).clamp(0.0, PI);
        let max_a = sanitize_f32(max_ang, PI).clamp(min_a, PI);
        let d_min_lim = (l1 * l1 + l2 * l2 - 2.0 * l1 * l2 * min_a.cos())
            .max(0.0)
            .sqrt();
        let d_max_lim = (l1 * l1 + l2 * l2 - 2.0 * l1 * l2 * max_a.cos())
            .max(0.0)
            .sqrt();
        min_reach = min_reach.max(d_min_lim);
        max_reach = max_reach.min(d_max_lim).max(min_reach);
    }

    let soft_ratio = sanitize_f32(soft_ik_ratio, 1.0).clamp(0.1, 1.0);
    let max_stretch = sanitize_f32(max_stretch_ratio, 1.0).max(1.0);
    let soft_start = max_reach * soft_ratio;

    let (eff_dist_raw, stretch_ratio, soft_ik_active) = if raw_dist <= soft_start {
        (raw_dist.clamp(min_reach, max_reach), 1.0, false)
    } else if max_stretch <= 1.0 + 1.0e-6 {
        if soft_ratio < 1.0 - 1.0e-6 {
            let span = (max_reach - soft_start).max(1.0e-5);
            let excess = raw_dist - soft_start;
            let d = soft_start + span * (1.0 - (-excess / span).exp());
            (d.clamp(min_reach, max_reach), 1.0, true)
        } else {
            (max_reach, 1.0, false)
        }
    } else if soft_ratio < 1.0 - 1.0e-6 {
        let span = (max_reach - soft_start).max(1.0e-5);
        let excess = raw_dist - soft_start;
        let soft_d = soft_start + span * (1.0 - (-excess / span).exp());
        let s = (raw_dist / soft_d.max(1.0e-5)).clamp(1.0, max_stretch);
        let d = (soft_d * s).min(raw_dist);
        (d, s, true)
    } else {
        let s = (raw_dist / max_reach.max(1.0e-5)).clamp(1.0, max_stretch);
        let d = raw_dist.min(max_reach * s);
        (d, s, false)
    };

    let l1_eff = l1 * stretch_ratio;
    let l2_eff = l2 * stretch_ratio;
    let min_eff = (l1_eff - l2_eff).abs() + 1.0e-5;
    let max_eff = (l1_eff + l2_eff) - 1.0e-5;
    let dist = eff_dist_raw.clamp(min_eff, max_eff);

    let dir = if raw_dist > 1.0e-6 {
        to_target / raw_dist
    } else {
        Vec3::NEG_Y
    };

    // Orthogonalize pole vector against `dir`.
    let raw_pole = match pole {
        PoleTarget::Position(p) => sanitize_vec3(p, root + Vec3::Z) - root,
        PoleTarget::Direction(d) => sanitize_vec3(d, Vec3::Z),
    };
    let pole_proj = raw_pole - dir * raw_pole.dot(dir);
    let base_pole = if pole_proj.length_squared() > EPS_LEN_SQ {
        pole_proj.normalize()
    } else if let Some(fb) = fallback_bend_dir {
        let fb_proj = fb - dir * fb.dot(dir);
        if fb_proj.length_squared() > EPS_LEN_SQ {
            fb_proj.normalize()
        } else {
            any_orthogonal(dir)
        }
    } else {
        any_orthogonal(dir)
    };

    let twist = sanitize_f32(twist_rad, 0.0);
    let pole_dir = if twist.abs() > 1.0e-6 {
        (Quat::from_axis_angle(dir, twist) * base_pole).normalize()
    } else {
        base_pole
    };

    // Bend plane normal is strictly orthogonal to both `dir` and `pole_dir` for all angles.
    let bend_normal = dir.cross(pole_dir).normalize();

    // Law of cosines at root joint.
    let cos_a = ((l1_eff * l1_eff + dist * dist - l2_eff * l2_eff) / (2.0 * l1_eff * dist))
        .clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();

    let mid_pos = root + dir * (l1_eff * cos_a) + pole_dir * (l1_eff * sin_a);
    let tip_pos = root + dir * dist;
    let reached = (tip_pos - target_pos).length() <= 1.0e-3;

    Ok(TwoBoneGeometry {
        root_pos: root,
        mid_pos,
        tip_pos,
        bend_normal,
        upper_len: l1_eff,
        lower_len: l2_eff,
        stretch_ratio,
        soft_ik_active,
        reached,
    })
}

/// Solve analytic two-bone IK directly onto `pose`, updating `world` in place.
///
/// `target.position`, `target.pole`, and `target.rotation` are expressed in the coordinate
/// frame of `root_transform` (pass [`Transform::IDENTITY`] for model/character space).
pub fn solve_two_bone_ik(
    skeleton: &IkSkeleton,
    pose: &mut Pose,
    world: &mut WorldPose,
    limb: &TwoBoneLimb,
    target: &TwoBoneTarget,
    root_transform: Transform,
) -> IkResult<TwoBoneSolveReport> {
    skeleton.validate_pose(pose)?;
    limb.validate(skeleton)?;
    if !target.position.is_finite()
        || !target.twist_rad.is_finite()
        || !target.weight.is_finite()
        || !target.rotation_weight.is_finite()
    {
        return Err(IkError::error(
            codes::NON_FINITE_INPUT,
            "two-bone target contains non-finite value",
        ));
    }
    let w = target.weight.clamp(0.0, 1.0);

    world.compute_from_pose_with_root(skeleton, pose, root_transform);

    let a = world.position(limb.root);
    let b = world.position(limb.mid);
    let c = world.position(limb.tip);
    let r_root_old = world.rotation(limb.root);
    let r_mid_old = world.rotation(limb.mid);

    let u0_raw = b - a;
    let v0_raw = c - b;
    let l1 = u0_raw.length();
    let l2 = v0_raw.length();

    if w <= 1.0e-6 {
        return Ok(TwoBoneSolveReport {
            reached: c.distance(target.position) <= 1.0e-3,
            target_error: c.distance(target.position),
            stretch_ratio: 1.0,
            soft_ik_active: false,
            upper_len: l1,
            lower_len: l2,
            root_pos: a,
            mid_pos: b,
            tip_pos: c,
        });
    }

    // Derive fallback bend direction from current pose (useful if pole aligns with target axis).
    let cur_chord = c - a;
    let fallback_bend = if let Some(ch_dir) = cur_chord.try_normalize() {
        let proj = u0_raw - ch_dir * u0_raw.dot(ch_dir);
        proj.try_normalize()
    } else {
        None
    };

    let geom = solve_two_bone_geometry(
        a,
        l1,
        l2,
        target.position,
        target.pole,
        fallback_bend,
        target.twist_rad,
        limb.soft_ik_ratio,
        limb.max_stretch_ratio,
        limb.mid_interior_angle_limits,
    )?;

    let u0 = u0_raw / l1;
    let v0 = v0_raw / l2;
    let u1 = (geom.mid_pos - a).normalize();
    let v1 = (geom.tip_pos - geom.mid_pos).normalize();

    // 1. Swing upper bone onto `u1`.
    let q_upper_swing = shortest_arc_with_fallback(u0, u1, Some(geom.bend_normal));
    let mut r_root_new = sanitize_quat(q_upper_swing * r_root_old);

    // 2. Align upper bone twist to the solved bend-plane normal without moving `mid_pos`.
    let cur_plane_normal = if let Some(hinge_local) = limb.hinge_axis_local {
        (r_root_new * hinge_local.normalize()).try_normalize()
    } else {
        let old_cross = cur_chord.cross(u0_raw);
        if old_cross.length_squared() > EPS_LEN_SQ {
            Some((q_upper_swing * old_cross.normalize()).normalize())
        } else {
            None
        }
    };

    if let Some(cur_n) = cur_plane_normal {
        let cur_n_perp = cur_n - u1 * cur_n.dot(u1);
        let dst_n_perp = geom.bend_normal - u1 * geom.bend_normal.dot(u1);
        if cur_n_perp.length_squared() > EPS_LEN_SQ && dst_n_perp.length_squared() > EPS_LEN_SQ {
            let cur_unit = cur_n_perp.normalize();
            let dst_unit = dst_n_perp.normalize();
            let sin_t = cur_unit.cross(dst_unit).dot(u1);
            let cos_t = cur_unit.dot(dst_unit).clamp(-1.0, 1.0);
            let roll_angle = sin_t.atan2(cos_t);
            if roll_angle.abs() > 1.0e-6 {
                let q_roll = Quat::from_axis_angle(u1, roll_angle);
                r_root_new = sanitize_quat(q_roll * r_root_new);
            }
        }
    } else if target.twist_rad.abs() > 1.0e-6 {
        // Limb started completely straight with no explicit hinge axis: apply explicit twist along upper bone.
        let q_roll = Quat::from_axis_angle(u1, target.twist_rad);
        r_root_new = sanitize_quat(q_roll * r_root_new);
    }

    // 3. Solve lower bone world rotation cleanly from the carried lower-bone direction.
    let root_delta = sanitize_quat(r_root_new * r_root_old.conjugate());
    let v_carried = (root_delta * v0).normalize();
    let q_mid = shortest_arc_with_fallback(v_carried, v1, Some(geom.bend_normal));
    let r_mid_new = sanitize_quat(q_mid * root_delta * r_mid_old);

    // 4. Write blended local rotation for `root`, update FK, then write blended local rotation for `mid`.
    let root_local_solved =
        world.world_to_local_rotation(skeleton, limb.root, r_root_new, root_transform.rotation);
    pose.locals[limb.root].rotation =
        slerp_shortest(pose.locals[limb.root].rotation, root_local_solved, w);

    // Apply translation-based stretch along direct bone offsets when stretch engaged.
    let effective_stretch = 1.0 + (geom.stretch_ratio - 1.0) * w;
    if (effective_stretch - 1.0).abs() > 1.0e-6 {
        scale_segment_translations(skeleton, pose, limb.root, limb.mid, effective_stretch);
        scale_segment_translations(skeleton, pose, limb.mid, limb.tip, effective_stretch);
    }

    // Recompute FK so intermediate bones (e.g. upper-arm twist) have updated world rotations before solving `mid`.
    world.compute_from_pose_with_root(skeleton, pose, root_transform);

    let mid_local_solved =
        world.world_to_local_rotation(skeleton, limb.mid, r_mid_new, root_transform.rotation);
    pose.locals[limb.mid].rotation =
        slerp_shortest(pose.locals[limb.mid].rotation, mid_local_solved, w);

    world.compute_from_pose_with_root(skeleton, pose, root_transform);

    // 5. Optional end-effector orientation match.
    if let Some(target_rot) = target.rotation {
        let rw = (target.rotation_weight.clamp(0.0, 1.0)) * w;
        if rw > 1.0e-6 {
            let tip_local_solved = world.world_to_local_rotation(
                skeleton,
                limb.tip,
                sanitize_quat(target_rot),
                root_transform.rotation,
            );
            pose.locals[limb.tip].rotation =
                slerp_shortest(pose.locals[limb.tip].rotation, tip_local_solved, rw);
            world.compute_from_pose_with_root(skeleton, pose, root_transform);
        }
    }

    // 6. Optional twist-bone redistribution (swing-twist decomposition).
    if !limb.twist_bones.is_empty() {
        apply_twist_bones(skeleton, pose, limb, w);
        world.compute_from_pose_with_root(skeleton, pose, root_transform);
    }

    let final_root = world.position(limb.root);
    let final_mid = world.position(limb.mid);
    let final_tip = world.position(limb.tip);
    let final_err = final_tip.distance(target.position);

    Ok(TwoBoneSolveReport {
        reached: final_err <= 1.0e-3,
        target_error: final_err,
        stretch_ratio: effective_stretch,
        soft_ik_active: geom.soft_ik_active,
        upper_len: final_mid.distance(final_root),
        lower_len: final_tip.distance(final_mid),
        root_pos: final_root,
        mid_pos: final_mid,
        tip_pos: final_tip,
    })
}

/// Uniformly scale local translations along the hierarchy path `(ancestor, descendant]`.
fn scale_segment_translations(
    skeleton: &IkSkeleton,
    pose: &mut Pose,
    ancestor: usize,
    descendant: usize,
    factor: f32,
) {
    let mut cur = descendant;
    while cur != ancestor {
        pose.locals[cur].translation *= factor;
        match skeleton.parent(cur) {
            Some(p) => cur = p,
            None => break,
        }
    }
}

/// Redistribute pure axial twist onto twist helper joints using exact swing-twist decomposition.
fn apply_twist_bones(skeleton: &IkSkeleton, pose: &mut Pose, limb: &TwoBoneLimb, weight: f32) {
    for tb in &limb.twist_bones {
        let Some(axis) = tb.axis_local.try_normalize() else {
            continue;
        };
        let src_joint = match tb.source {
            TwistSource::Upper => limb.root,
            TwistSource::Lower => limb.tip,
        };
        let src_rest = skeleton.joints()[src_joint].rest.rotation;
        let src_local = pose.locals[src_joint].rotation;
        let rel = sanitize_quat(src_rest.conjugate() * src_local);
        let (_swing, twist) = swing_twist_decomposition(rel, axis);
        let twist_angle = signed_twist_angle(twist, axis);
        let target_twist_angle = twist_angle * tb.share.clamp(0.0, 1.0) * weight;

        let twist_rest = skeleton.joints()[tb.twist_joint].rest.rotation;
        let twist_rot = sanitize_quat(twist_rest * Quat::from_axis_angle(axis, target_twist_angle));
        pose.locals[tb.twist_joint].rotation =
            slerp_shortest(pose.locals[tb.twist_joint].rotation, twist_rot, weight);

        // If the twist bone is an ancestor of the tip (e.g. ForearmTwist -> Hand), counter-rotate
        // the source joint's twist so the net world orientation of the hand stays exact!
        if tb.source == TwistSource::Lower && skeleton.is_ancestor(tb.twist_joint, limb.tip) {
            let counter = Quat::from_axis_angle(axis, -target_twist_angle);
            pose.locals[limb.tip].rotation =
                sanitize_quat(counter * pose.locals[limb.tip].rotation);
        }
    }
}
