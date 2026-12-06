//! Humanoid skeleton validator with `aether-diag` coded diagnostics (`AE-RIG-0001`..`AE-RIG-0020`)
//! and machine-readable JSON validation reports.
//!
//! Checks:
//! - Structural integrity: non-empty skeleton, unique bone names, valid parent indices, cycle-free tree, bone budget.
//! - Transform hygiene: finite TRS, non-zero scale, no mirrored/negative scale, uniform scale warning, unit quaternion rest rotations.
//! - Humanoid contract: 1-to-1 mapping (no duplicates), all 15 required bones present, ancestor-descendant hierarchy validity, optional mapping confidence gate.
//! - Rest-pose sanity: canonical vertical ordering (`Foot < LowerLeg < UpperLeg <= Hips <= Spine < Head`), bilateral lateral separation/consistency, arm symmetry, spine lean, excessive rest bend.
//! - Bone-length ratios: degenerate bone lengths, total height range, thigh/shin ratio, upper-arm/forearm ratio, bilateral L/R length symmetry, leg/height and arm/height proportions.
//! - Joint limits & twist bone configuration validity.

use crate::humanoid::{BoneSide, HumanoidBone, HumanoidMapping, JointLimit};
use crate::math::{angle_between_deg, quat_angle, sanitize_quat, signed_twist_angle};
use crate::pose::{analyze_rest_pose, RestPoseAnalysis};
use crate::profile::RigProfile;
use crate::retarget::{measure_ground_y, measure_leg_length};
use crate::skeleton::RigSkeleton;
use aether_diag::{codes, Diagnostic, Report};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// Configurable thresholds for [`validate_skeleton`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ValidatorConfig {
    /// Character bone count warning budget (matches `docs/studio/budgets.json`: `256`).
    pub max_bones: usize,
    /// Relative tolerance for uniform scale check (`|max - min| / max <= tol`).
    pub non_uniform_scale_tol: f32,
    /// Unit quaternion length tolerance (`|len(q) - 1.0| <= tol`).
    pub rotation_norm_tol: f32,
    /// Minimum acceptable character height in metres.
    pub min_height_m: f32,
    /// Maximum acceptable character height in metres.
    pub max_height_m: f32,
    /// Minimum body bone segment length in metres.
    pub min_body_bone_length_m: f32,
    /// Minimum limb segment ratio (`upper / lower`, e.g. thigh/shin or upperarm/forearm).
    pub min_segment_ratio: f32,
    /// Maximum limb segment ratio (`upper / lower`).
    pub max_segment_ratio: f32,
    /// Maximum allowed L/R limb length asymmetry fraction (`0.12` = 12%).
    pub max_bilateral_asymmetry: f32,
    /// Maximum allowed rest-pose arm elevation asymmetry in degrees.
    pub max_arm_pose_asymmetry_deg: f32,
    /// Maximum allowed rest-pose elbow/knee bend angle in degrees before warning.
    pub max_rest_limb_bend_deg: f32,
    /// Maximum allowed rest-pose spine lean from canonical `+Y` in degrees.
    pub max_spine_lean_deg: f32,
    /// Optional minimum auto-mapping confidence threshold (emits `AE-RIG-0018` if below).
    pub min_mapping_confidence: f32,
}

impl Default for ValidatorConfig {
    fn default() -> Self {
        Self {
            max_bones: 256,
            non_uniform_scale_tol: 0.01,
            rotation_norm_tol: 0.01,
            min_height_m: 0.40,
            max_height_m: 4.00,
            min_body_bone_length_m: 0.005,
            min_segment_ratio: 0.55,
            max_segment_ratio: 1.85,
            max_bilateral_asymmetry: 0.12,
            max_arm_pose_asymmetry_deg: 20.0,
            max_rest_limb_bend_deg: 45.0,
            max_spine_lean_deg: 35.0,
            min_mapping_confidence: 0.75,
        }
    }
}

/// Quantitative skeleton measurements attached to [`RigValidationReport`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RigValidationMetrics {
    pub joint_count: usize,
    pub mapped_required: usize,
    pub total_required: usize,
    pub mapped_optional: usize,
    pub estimated_height_m: f32,
    pub hips_height_m: f32,
    pub left_leg_length_m: f32,
    pub right_leg_length_m: f32,
    pub left_arm_length_m: f32,
    pub right_arm_length_m: f32,
    pub rest_pose: RestPoseAnalysis,
}

/// Machine-readable validation output combining an `aether.diag.v1` [`Report`] and quantitative rig metrics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RigValidationReport {
    pub asset: Option<String>,
    pub report: Report,
    pub metrics: RigValidationMetrics,
}

impl RigValidationReport {
    /// True when no `Severity::Error` diagnostics were recorded.
    pub fn is_ok(&self) -> bool {
        self.report.ok
    }

    /// Check whether a specific `AE-RIG-NNNN` code appears in the report.
    pub fn has_code(&self, code: &str) -> bool {
        self.report.diagnostics.iter().any(|d| d.code == code)
    }

    /// Serialize the full machine-readable report to pretty JSON.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        let mut s = serde_json::to_string_pretty(self)?;
        s.push('\n');
        Ok(s)
    }
}

/// Validate a humanoid [`RigSkeleton`], [`HumanoidMapping`], optional [`RigProfile`] (for joint
/// limits & twist configs), and optional auto-map confidence score.
pub fn validate_skeleton(
    skeleton: &RigSkeleton,
    mapping: &HumanoidMapping,
    profile: Option<&RigProfile>,
    mapping_confidence: Option<f32>,
    asset: Option<&str>,
    config: &ValidatorConfig,
) -> RigValidationReport {
    let mut diags: Vec<Diagnostic> = Vec::new();
    let asset_str = asset.unwrap_or(&skeleton.name);

    let tag = |d: Diagnostic| -> Diagnostic {
        if asset_str.is_empty() {
            d
        } else {
            d.with_asset(asset_str)
        }
    };

    // 1. Structural integrity checks.
    if skeleton.is_empty() {
        diags.push(tag(Diagnostic::new(
            &codes::RIG_EMPTY_SKELETON,
            "skeleton contains zero joints",
        )
        .with_span("joints")));
        return RigValidationReport {
            asset: (!asset_str.is_empty()).then(|| asset_str.to_string()),
            report: Report::from_diagnostics(diags),
            metrics: RigValidationMetrics {
                total_required: HumanoidBone::REQUIRED.len(),
                ..Default::default()
            },
        };
    }

    if skeleton.len() > config.max_bones {
        diags.push(tag(Diagnostic::new(
            &codes::RIG_EXCESSIVE_BONES,
            format!(
                "skeleton has {} joints; character budget is 1..={}",
                skeleton.len(),
                config.max_bones
            ),
        )
        .with_span("joints")
        .with_fix_args(
            json!({ "bones": skeleton.len(), "max": config.max_bones }),
        )));
    }

    // Duplicate bone names.
    let mut name_first_seen: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, j) in skeleton.joints.iter().enumerate() {
        if let Some(first) = name_first_seen.insert(j.name.as_str(), i) {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_DUPLICATE_BONE_NAME,
                format!(
                    "joint[{i}] '{}' duplicates bone name of joint[{first}]",
                    j.name
                ),
            )
            .with_span(format!("joints[{i}]"))
            .with_fix_args(
                json!({ "joint": i, "duplicate_of": first, "name": j.name }),
            )));
        }
    }

    // Invalid parent links & cycles.
    for (i, j) in skeleton.joints.iter().enumerate() {
        if let Some(p) = j.parent {
            if p >= skeleton.len() || p == i {
                diags.push(tag(Diagnostic::new(
                    &codes::RIG_INVALID_PARENT,
                    format!(
                        "joint[{i}] '{}' has invalid parent index {p} (joint count {})",
                        j.name,
                        skeleton.len()
                    ),
                )
                .with_span(format!("joints[{i}].parent"))
                .with_fix_args(json!({ "joint": i, "parent": p }))));
            }
        }
    }

    // Detect cycles explicitly via 3-color DFS so we report the offending cycle joint deterministically.
    if let Some(cycle_joint) = find_cycle_joint(skeleton) {
        diags.push(tag(Diagnostic::new(
            &codes::RIG_CYCLE,
            format!(
                "parent chain through joint[{cycle_joint}] '{}' forms a cycle",
                skeleton.joints[cycle_joint].name
            ),
        )
        .with_span(format!("joints[{cycle_joint}].parent"))
        .with_fix_args(json!({ "joint": cycle_joint }))));
    }

    // 2. Per-joint rest transform hygiene.
    for (i, j) in skeleton.joints.iter().enumerate() {
        let tf = j.rest;
        if !tf.is_finite() {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_NON_FINITE_TRANSFORM,
                format!("joint[{i}] '{}' has NaN or infinite rest transform", j.name),
            )
            .with_span(format!("joints[{i}].rest"))
            .with_fix_args(json!({ "joint": i }))));
            continue;
        }

        // Rotation normalization check.
        let q_len = tf.rotation.length();
        if (q_len - 1.0).abs() > config.rotation_norm_tol {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_UNNORMALIZED_ROTATION,
                format!(
                    "joint[{i}] '{}' rest rotation length is {q_len:.4} (expected 1.0)",
                    j.name
                ),
            )
            .with_span(format!("joints[{i}].rest.rotation"))
            .with_fix_args(json!({ "joint": i, "length": q_len }))));
        }

        // Scale checks: zero, mirrored/negative, non-uniform.
        let s = tf.scale;
        let min_abs = s.x.abs().min(s.y.abs()).min(s.z.abs());
        let max_abs = s.x.abs().max(s.y.abs()).max(s.z.abs());

        if min_abs < 1.0e-4 {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_ZERO_SCALE,
                format!(
                    "joint[{i}] '{}' has near-zero rest scale [{:.4}, {:.4}, {:.4}]",
                    j.name, s.x, s.y, s.z
                ),
            )
            .with_span(format!("joints[{i}].rest.scale"))
            .with_fix_args(json!({ "joint": i, "scale": [s.x, s.y, s.z] }))));
        } else if s.x < 0.0 || s.y < 0.0 || s.z < 0.0 {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_MIRRORED_SCALE,
                format!(
                    "joint[{i}] '{}' has negative/mirrored rest scale [{:.4}, {:.4}, {:.4}]",
                    j.name, s.x, s.y, s.z
                ),
            )
            .with_span(format!("joints[{i}].rest.scale"))
            .with_fix_args(json!({ "joint": i, "scale": [s.x, s.y, s.z] }))));
        } else if max_abs > 1.0e-4 && (max_abs - min_abs) / max_abs > config.non_uniform_scale_tol {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_NON_UNIFORM_SCALE,
                format!(
                    "joint[{i}] '{}' has non-uniform rest scale [{:.4}, {:.4}, {:.4}]",
                    j.name, s.x, s.y, s.z
                ),
            )
            .with_span(format!("joints[{i}].rest.scale"))
            .with_fix_args(json!({ "joint": i, "scale": [s.x, s.y, s.z] }))));
        }
    }

    // 3. Humanoid mapping & canonical hierarchy checks.
    let mut joint_owners: BTreeMap<usize, HumanoidBone> = BTreeMap::new();
    for (&bone, &idx) in &mapping.bone_to_joint {
        if idx >= skeleton.len() {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_INVALID_PARENT,
                format!(
                    "mapped bone '{}' references out-of-range joint index {idx} (len {})",
                    bone.canonical_name(),
                    skeleton.len()
                ),
            )
            .with_span(format!("mapping.{}", bone.canonical_name()))
            .with_fix_args(json!({ "bone": bone.canonical_name(), "joint": idx }))));
            continue;
        }
        if let Some(prev_bone) = joint_owners.insert(idx, bone) {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_DUPLICATE_MAPPING,
                format!(
                    "canonical bones '{}' and '{}' both map to joint[{idx}] '{}'",
                    prev_bone.canonical_name(),
                    bone.canonical_name(),
                    skeleton.joints[idx].name
                ),
            )
            .with_span(format!("mapping.{}", bone.canonical_name()))
            .with_fix_args(json!({
                "bone_a": prev_bone.canonical_name(),
                "bone_b": bone.canonical_name(),
                "joint": idx
            }))));
        }
    }

    for &req in &HumanoidBone::REQUIRED {
        if !mapping.contains(req) {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_MISSING_REQUIRED_BONE,
                format!(
                    "required humanoid bone '{}' is not mapped",
                    req.canonical_name()
                ),
            )
            .with_span(format!("mapping.{}", req.canonical_name()))
            .with_fix_args(json!({ "bone": req.canonical_name() }))));
        }
    }

    // Ancestor-descendant hierarchy check for all mapped bones.
    for (&bone, &idx) in &mapping.bone_to_joint {
        if idx >= skeleton.len() {
            continue;
        }
        if let Some((anc_bone, anc_idx)) = mapping.nearest_mapped_ancestor(bone) {
            if anc_idx < skeleton.len() && !skeleton.is_ancestor(anc_idx, idx) {
                diags.push(tag(
                    Diagnostic::new(
                        &codes::RIG_BAD_HIERARCHY,
                        format!(
                            "bone '{}' (joint[{idx}] '{}') must be a descendant of '{}' (joint[{anc_idx}] '{}')",
                            bone.canonical_name(),
                            skeleton.joints[idx].name,
                            anc_bone.canonical_name(),
                            skeleton.joints[anc_idx].name
                        ),
                    )
                    .with_span(format!("mapping.{}", bone.canonical_name()))
                    .with_fix_args(json!({
                        "bone": bone.canonical_name(),
                        "expected_ancestor": anc_bone.canonical_name()
                    })),
                ));
            }
        }
    }

    if let Some(conf) = mapping_confidence {
        if conf < config.min_mapping_confidence {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_LOW_MAPPING_CONFIDENCE,
                format!(
                    "automatic humanoid mapping confidence is {conf:.2} (below {:.2})",
                    config.min_mapping_confidence
                ),
            )
            .with_span("mapping")
            .with_fix_args(json!({
                "confidence": conf,
                "min_confidence": config.min_mapping_confidence
            }))));
        }
    }

    // Compute canonical rest positions & metrics for rest-pose & proportion checks.
    let rest_pose = skeleton.rest_pose();
    let canon_pos = skeleton.compute_canonical_world_positions(&rest_pose);
    let rest_pose_analysis = analyze_rest_pose(skeleton, mapping);

    let (min_y, max_y) = canon_pos
        .iter()
        .filter(|p| p.y.is_finite())
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.y), hi.max(p.y))
        });
    let estimated_height_m = if min_y.is_finite() && max_y.is_finite() {
        (max_y - min_y).max(0.0)
    } else {
        0.0
    };
    let ground_y = measure_ground_y(mapping, &canon_pos);
    let hips_height_m = mapping
        .get(HumanoidBone::Hips)
        .filter(|&i| i < canon_pos.len())
        .map_or(0.0, |i| (canon_pos[i].y - ground_y).max(0.0));

    let seg_len = |a: HumanoidBone, b: HumanoidBone| -> Option<f32> {
        let ia = mapping.get(a).filter(|&i| i < canon_pos.len())?;
        let ib = mapping.get(b).filter(|&i| i < canon_pos.len())?;
        Some(canon_pos[ia].distance(canon_pos[ib]))
    };

    let left_thigh = seg_len(HumanoidBone::LeftUpperLeg, HumanoidBone::LeftLowerLeg);
    let left_shin = seg_len(HumanoidBone::LeftLowerLeg, HumanoidBone::LeftFoot);
    let right_thigh = seg_len(HumanoidBone::RightUpperLeg, HumanoidBone::RightLowerLeg);
    let right_shin = seg_len(HumanoidBone::RightLowerLeg, HumanoidBone::RightFoot);

    let left_uarm = seg_len(HumanoidBone::LeftUpperArm, HumanoidBone::LeftLowerArm);
    let left_farm = seg_len(HumanoidBone::LeftLowerArm, HumanoidBone::LeftHand);
    let right_uarm = seg_len(HumanoidBone::RightUpperArm, HumanoidBone::RightLowerArm);
    let right_farm = seg_len(HumanoidBone::RightLowerArm, HumanoidBone::RightHand);

    let left_leg_length_m = match (left_thigh, left_shin) {
        (Some(a), Some(b)) => a + b,
        _ => 0.0,
    };
    let right_leg_length_m = match (right_thigh, right_shin) {
        (Some(a), Some(b)) => a + b,
        _ => 0.0,
    };
    let left_arm_length_m = match (left_uarm, left_farm) {
        (Some(a), Some(b)) => a + b,
        _ => 0.0,
    };
    let right_arm_length_m = match (right_uarm, right_farm) {
        (Some(a), Some(b)) => a + b,
        _ => 0.0,
    };

    // 4. Rest-pose sanity checks (`AE-RIG-0013`).
    check_rest_pose_sanity(
        mapping,
        &canon_pos,
        &rest_pose_analysis,
        config,
        &tag,
        &mut diags,
    );

    // 5. Bone-length ratios & proportions (`AE-RIG-0014`).
    check_bone_lengths_and_proportions(
        mapping,
        &canon_pos,
        estimated_height_m,
        left_thigh,
        left_shin,
        right_thigh,
        right_shin,
        left_uarm,
        left_farm,
        right_uarm,
        right_farm,
        config,
        &tag,
        &mut diags,
    );

    // 6. Joint limits (`AE-RIG-0015`, `AE-RIG-0016`) & Twist config (`AE-RIG-0020`).
    if let Some(prof) = profile {
        check_joint_limits(skeleton, mapping, &prof.joint_limits, &tag, &mut diags);
        check_twist_profile(skeleton, prof, &tag, &mut diags);
    }

    let mapped_required = HumanoidBone::REQUIRED
        .iter()
        .filter(|b| mapping.contains(**b))
        .count();
    let mapped_optional = mapping
        .bone_to_joint
        .keys()
        .filter(|b| !b.is_required())
        .count();

    let metrics = RigValidationMetrics {
        joint_count: skeleton.len(),
        mapped_required,
        total_required: HumanoidBone::REQUIRED.len(),
        mapped_optional,
        estimated_height_m,
        hips_height_m,
        left_leg_length_m,
        right_leg_length_m,
        left_arm_length_m,
        right_arm_length_m,
        rest_pose: rest_pose_analysis,
    };

    let mut report = Report::from_diagnostics(diags);
    if let Some(stats_obj) = report.stats.as_object_mut() {
        let rounded_h = ((metrics.estimated_height_m as f64) * 10_000.0).round() / 10_000.0;
        stats_obj.insert("joints".into(), json!(metrics.joint_count));
        stats_obj.insert("mapped_required".into(), json!(metrics.mapped_required));
        stats_obj.insert("total_required".into(), json!(metrics.total_required));
        stats_obj.insert("estimated_height_m".into(), json!(rounded_h));
    }

    RigValidationReport {
        asset: (!asset_str.is_empty()).then(|| asset_str.to_string()),
        report,
        metrics,
    }
}

fn check_rest_pose_sanity(
    mapping: &HumanoidMapping,
    canon_pos: &[Vec3],
    analysis: &RestPoseAnalysis,
    config: &ValidatorConfig,
    tag: &dyn Fn(Diagnostic) -> Diagnostic,
    diags: &mut Vec<Diagnostic>,
) {
    let pos = |b: HumanoidBone| {
        mapping
            .get(b)
            .filter(|&i| i < canon_pos.len())
            .map(|i| canon_pos[i])
    };

    // Vertical ordering: Head > Hips, UpperLeg > LowerLeg > Foot
    if let (Some(hips), Some(head)) = (pos(HumanoidBone::Hips), pos(HumanoidBone::Head)) {
        if head.y <= hips.y {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_REST_POSE_INSANE,
                format!(
                    "rest pose inverted: head Y ({:.3}m) is not above hips Y ({:.3}m)",
                    head.y, hips.y
                ),
            )
            .with_span("rest_pose.vertical")));
        }
    }

    for (side_name, u_b, l_b, f_b) in [
        (
            "left_leg",
            HumanoidBone::LeftUpperLeg,
            HumanoidBone::LeftLowerLeg,
            HumanoidBone::LeftFoot,
        ),
        (
            "right_leg",
            HumanoidBone::RightUpperLeg,
            HumanoidBone::RightLowerLeg,
            HumanoidBone::RightFoot,
        ),
    ] {
        if let (Some(u), Some(l), Some(f)) = (pos(u_b), pos(l_b), pos(f_b)) {
            if !(u.y > l.y && l.y > f.y) {
                diags.push(tag(
                    Diagnostic::new(
                        &codes::RIG_REST_POSE_INSANE,
                        format!(
                            "{side_name} vertical ordering broken (thigh={:.3}m, knee={:.3}m, foot={:.3}m)",
                            u.y, l.y, f.y
                        ),
                    )
                    .with_span(format!("rest_pose.{side_name}")),
                ));
            }
        }
    }

    // Bilateral lateral consistency: all left bones should sit on one side of X=0 and all right
    // bones on the opposite side.
    let mut left_signs: Vec<(HumanoidBone, f32)> = Vec::new();
    let mut right_signs: Vec<(HumanoidBone, f32)> = Vec::new();
    for b in [
        HumanoidBone::LeftUpperArm,
        HumanoidBone::LeftHand,
        HumanoidBone::LeftUpperLeg,
        HumanoidBone::LeftFoot,
        HumanoidBone::RightUpperArm,
        HumanoidBone::RightHand,
        HumanoidBone::RightUpperLeg,
        HumanoidBone::RightFoot,
    ] {
        if let Some(p) = pos(b) {
            if p.x.abs() > 0.01 {
                match b.side() {
                    BoneSide::Left => left_signs.push((b, p.x.signum())),
                    BoneSide::Right => right_signs.push((b, p.x.signum())),
                    BoneSide::Center => {}
                }
            }
        }
    }
    if let (Some(&(_, l0)), Some(&(_, r0))) = (left_signs.first(), right_signs.first()) {
        let same_side_collision = l0 * r0 > 0.0;
        let left_inconsistent = left_signs.iter().any(|&(_, s)| s * l0 < 0.0);
        let right_inconsistent = right_signs.iter().any(|&(_, s)| s * r0 < 0.0);
        if same_side_collision || left_inconsistent || right_inconsistent {
            diags.push(tag(
                Diagnostic::new(
                    &codes::RIG_REST_POSE_INSANE,
                    "left and right limb joints are not cleanly separated on opposite sides of the sagittal plane",
                )
                .with_span("rest_pose.bilateral_side"),
            ));
        }
    }

    // Arm elevation asymmetry
    let arm_asym = (analysis.left_arm_angle_deg - analysis.right_arm_angle_deg).abs();
    if arm_asym > config.max_arm_pose_asymmetry_deg {
        diags.push(tag(Diagnostic::new(
            &codes::RIG_REST_POSE_INSANE,
            format!(
                "rest pose arms are asymmetric by {arm_asym:.1} deg (L={:.1} deg, R={:.1} deg)",
                analysis.left_arm_angle_deg, analysis.right_arm_angle_deg
            ),
        )
        .with_span("rest_pose.arm_symmetry")));
    }

    // Excessive rest elbow/knee bend
    for (name, bend) in [
        ("left_elbow", analysis.left_forearm_bend_deg),
        ("right_elbow", analysis.right_forearm_bend_deg),
        ("left_knee", analysis.left_knee_bend_deg),
        ("right_knee", analysis.right_knee_bend_deg),
    ] {
        if bend > config.max_rest_limb_bend_deg {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_REST_POSE_INSANE,
                format!(
                    "{name} is bent {bend:.1} deg in rest pose (max recommended {:.1} deg)",
                    config.max_rest_limb_bend_deg
                ),
            )
            .with_span(format!("rest_pose.{name}"))));
        }
    }

    if analysis.spine_lean_deg > config.max_spine_lean_deg {
        diags.push(tag(Diagnostic::new(
            &codes::RIG_REST_POSE_INSANE,
            format!(
                "rest pose torso leans {:.1} deg from vertical up (max {:.1} deg)",
                analysis.spine_lean_deg, config.max_spine_lean_deg
            ),
        )
        .with_span("rest_pose.spine_lean")));
    }
}

#[allow(clippy::too_many_arguments)]
fn check_bone_lengths_and_proportions(
    mapping: &HumanoidMapping,
    canon_pos: &[Vec3],
    estimated_height_m: f32,
    left_thigh: Option<f32>,
    left_shin: Option<f32>,
    right_thigh: Option<f32>,
    right_shin: Option<f32>,
    left_uarm: Option<f32>,
    left_farm: Option<f32>,
    right_uarm: Option<f32>,
    right_farm: Option<f32>,
    config: &ValidatorConfig,
    tag: &dyn Fn(Diagnostic) -> Diagnostic,
    diags: &mut Vec<Diagnostic>,
) {
    // Check total height range when core vertical bones are mapped.
    if mapping.contains(HumanoidBone::Head)
        && (mapping.contains(HumanoidBone::LeftFoot) || mapping.contains(HumanoidBone::RightFoot))
        && (estimated_height_m < config.min_height_m || estimated_height_m > config.max_height_m)
    {
        diags.push(tag(
            Diagnostic::new(
                &codes::RIG_BONE_LENGTH_RATIO,
                format!(
                    "estimated character height {estimated_height_m:.3}m is outside humanoid range [{:.2}m, {:.2}m]",
                    config.min_height_m, config.max_height_m
                ),
            )
            .with_span("proportions.height")
            .with_fix_args(json!({
                "height_m": estimated_height_m,
                "min_m": config.min_height_m,
                "max_m": config.max_height_m
            })),
        ));
    }

    // Check degenerate/zero-length body segments.
    for (name, len_opt) in [
        ("left_thigh", left_thigh),
        ("left_shin", left_shin),
        ("right_thigh", right_thigh),
        ("right_shin", right_shin),
        ("left_upper_arm", left_uarm),
        ("left_forearm", left_farm),
        ("right_upper_arm", right_uarm),
        ("right_forearm", right_farm),
    ] {
        if let Some(len) = len_opt {
            if len < config.min_body_bone_length_m {
                diags.push(tag(Diagnostic::new(
                    &codes::RIG_BONE_LENGTH_RATIO,
                    format!(
                        "{name} segment length {len:.5}m is degenerate (< {:.4}m)",
                        config.min_body_bone_length_m
                    ),
                )
                .with_span(format!("proportions.{name}"))));
            }
        }
    }

    // Upper/lower limb segment ratios.
    for (name, upper_opt, lower_opt) in [
        ("left_leg_ratio", left_thigh, left_shin),
        ("right_leg_ratio", right_thigh, right_shin),
        ("left_arm_ratio", left_uarm, left_farm),
        ("right_arm_ratio", right_uarm, right_farm),
    ] {
        if let (Some(u), Some(l)) = (upper_opt, lower_opt) {
            if u >= config.min_body_bone_length_m && l >= config.min_body_bone_length_m {
                let r = u / l;
                if r < config.min_segment_ratio || r > config.max_segment_ratio {
                    diags.push(tag(
                        Diagnostic::new(
                            &codes::RIG_BONE_LENGTH_RATIO,
                            format!(
                                "{name} (upper/lower = {r:.2}) is outside humanoid bounds [{:.2}, {:.2}]",
                                config.min_segment_ratio, config.max_segment_ratio
                            ),
                        )
                        .with_span(format!("proportions.{name}")),
                    ));
                }
            }
        }
    }

    // Bilateral symmetry of leg & arm total lengths.
    if let (Some(lt), Some(ls), Some(rt), Some(rs)) =
        (left_thigh, left_shin, right_thigh, right_shin)
    {
        let l_tot = lt + ls;
        let r_tot = rt + rs;
        let denom = l_tot.max(r_tot);
        if denom > config.min_body_bone_length_m {
            let asym = (l_tot - r_tot).abs() / denom;
            if asym > config.max_bilateral_asymmetry {
                diags.push(tag(Diagnostic::new(
                    &codes::RIG_BONE_LENGTH_RATIO,
                    format!(
                        "leg lengths are asymmetric by {:.1}% (L={l_tot:.3}m, R={r_tot:.3}m)",
                        asym * 100.0
                    ),
                )
                .with_span("proportions.leg_symmetry")));
            }
        }
    }
    if let (Some(lu), Some(lf), Some(ru), Some(rf)) = (left_uarm, left_farm, right_uarm, right_farm)
    {
        let l_tot = lu + lf;
        let r_tot = ru + rf;
        let denom = l_tot.max(r_tot);
        if denom > config.min_body_bone_length_m {
            let asym = (l_tot - r_tot).abs() / denom;
            if asym > config.max_bilateral_asymmetry {
                diags.push(tag(Diagnostic::new(
                    &codes::RIG_BONE_LENGTH_RATIO,
                    format!(
                        "arm lengths are asymmetric by {:.1}% (L={l_tot:.3}m, R={r_tot:.3}m)",
                        asym * 100.0
                    ),
                )
                .with_span("proportions.arm_symmetry")));
            }
        }
    }

    // Leg length vs height proportion.
    let avg_leg = measure_leg_length(mapping, canon_pos);
    if estimated_height_m > config.min_height_m && left_thigh.is_some() && left_shin.is_some() {
        let leg_ratio = avg_leg / estimated_height_m;
        if !(0.22..=0.75).contains(&leg_ratio) {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_BONE_LENGTH_RATIO,
                format!(
                    "leg-to-height ratio {leg_ratio:.2} is outside humanoid bounds [0.22, 0.75]"
                ),
            )
            .with_span("proportions.leg_to_height")));
        }
    }
}

fn check_joint_limits(
    skeleton: &RigSkeleton,
    mapping: &HumanoidMapping,
    limits: &BTreeMap<HumanoidBone, JointLimit>,
    tag: &dyn Fn(Diagnostic) -> Diagnostic,
    diags: &mut Vec<Diagnostic>,
) {
    for (&bone, limit) in limits {
        if !limit.is_valid() {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_INVALID_JOINT_LIMIT,
                format!(
                    "joint limit for '{}' has invalid bounds (swing={}, twist=[{}, {}])",
                    bone.canonical_name(),
                    limit.max_swing_deg,
                    limit.min_twist_deg,
                    limit.max_twist_deg
                ),
            )
            .with_span(format!("joint_limits.{}", bone.canonical_name()))
            .with_fix_args(json!({ "bone": bone.canonical_name() }))));
            continue;
        }

        // Check whether a limb's rest bend or local twist already violates its configured limit.
        let Some(joint_idx) = mapping.get(bone) else {
            continue;
        };
        if joint_idx >= skeleton.len() {
            continue;
        }

        // For elbow and knee hinge joints, verify geometric bend angle against max_swing_deg.
        let bend_deg = match bone {
            HumanoidBone::LeftLowerArm => geometric_bend_deg(
                skeleton,
                mapping,
                HumanoidBone::LeftUpperArm,
                bone,
                HumanoidBone::LeftHand,
            ),
            HumanoidBone::RightLowerArm => geometric_bend_deg(
                skeleton,
                mapping,
                HumanoidBone::RightUpperArm,
                bone,
                HumanoidBone::RightHand,
            ),
            HumanoidBone::LeftLowerLeg => geometric_bend_deg(
                skeleton,
                mapping,
                HumanoidBone::LeftUpperLeg,
                bone,
                HumanoidBone::LeftFoot,
            ),
            HumanoidBone::RightLowerLeg => geometric_bend_deg(
                skeleton,
                mapping,
                HumanoidBone::RightUpperLeg,
                bone,
                HumanoidBone::RightFoot,
            ),
            _ => None,
        };
        if let Some(bend) = bend_deg {
            if bend > limit.max_swing_deg + 1.0 {
                diags.push(tag(
                    Diagnostic::new(
                        &codes::RIG_REST_OUTSIDE_LIMIT,
                        format!(
                            "rest bend ({bend:.1} deg) of '{}' exceeds configured max_swing_deg ({:.1} deg)",
                            bone.canonical_name(),
                            limit.max_swing_deg
                        ),
                    )
                    .with_span(format!("joint_limits.{}", bone.canonical_name())),
                ));
            }
        }

        // Also check if an extreme local twist or non-identity rest rotation exceeds tight zero-range limits.
        let local_rot = sanitize_quat(skeleton.joints[joint_idx].rest.rotation);
        let twist_axis = skeleton
            .children(joint_idx)
            .first()
            .and_then(|&c| skeleton.joints[c].rest.translation.try_normalize())
            .unwrap_or(Vec3::Y);
        let rest_twist_deg = signed_twist_angle(local_rot, twist_axis).to_degrees();
        let rest_total_deg = quat_angle(local_rot).to_degrees();
        if limit.max_swing_deg == 0.0 && rest_total_deg > 1.0 {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_REST_OUTSIDE_LIMIT,
                format!(
                    "rest rotation ({rest_total_deg:.1} deg) of '{}' violates zero-swing lock",
                    bone.canonical_name()
                ),
            )
            .with_span(format!("joint_limits.{}", bone.canonical_name()))));
        } else if limit.min_twist_deg > 0.0 || limit.max_twist_deg < 0.0 {
            // Non-zero rest offset required by asymmetric twist bounds: check rest_twist_deg falls inside.
            if rest_twist_deg < limit.min_twist_deg - 1.0
                || rest_twist_deg > limit.max_twist_deg + 1.0
            {
                diags.push(tag(
                    Diagnostic::new(
                        &codes::RIG_REST_OUTSIDE_LIMIT,
                        format!(
                            "rest twist ({rest_twist_deg:.1} deg) of '{}' lies outside [{:.1}, {:.1}] deg",
                            bone.canonical_name(),
                            limit.min_twist_deg,
                            limit.max_twist_deg
                        ),
                    )
                    .with_span(format!("joint_limits.{}", bone.canonical_name())),
                ));
            }
        }
    }
}

fn check_twist_profile(
    skeleton: &RigSkeleton,
    profile: &RigProfile,
    tag: &dyn Fn(Diagnostic) -> Diagnostic,
    diags: &mut Vec<Diagnostic>,
) {
    for (i, tb) in profile.twist_bones.iter().enumerate() {
        let twist_idx = skeleton
            .find_joint(&tb.twist_bone)
            .or_else(|| skeleton.find_joint_ignore_ascii_case(&tb.twist_bone));
        let driver_idx = skeleton
            .find_joint(&tb.driver_bone)
            .or_else(|| skeleton.find_joint_ignore_ascii_case(&tb.driver_bone));

        let bad_joints = twist_idx.is_none() || driver_idx.is_none() || twist_idx == driver_idx;
        let bad_axis =
            !tb.local_twist_axis.is_finite() || tb.local_twist_axis.length_squared() <= 1.0e-8;
        let bad_weight = !tb.weight.is_finite() || !(-2.0..=2.0).contains(&tb.weight);

        if bad_joints || bad_axis || bad_weight {
            diags.push(tag(Diagnostic::new(
                &codes::RIG_INVALID_TWIST_CONFIG,
                format!(
                    "twist_bones[{i}] ('{}' <- '{}') has invalid joint ref, axis, or weight ({})",
                    tb.twist_bone, tb.driver_bone, tb.weight
                ),
            )
            .with_span(format!("twist_bones[{i}]"))));
        }
    }
}

fn geometric_bend_deg(
    skeleton: &RigSkeleton,
    mapping: &HumanoidMapping,
    parent_b: HumanoidBone,
    mid_b: HumanoidBone,
    child_b: HumanoidBone,
) -> Option<f32> {
    let canon = skeleton.compute_canonical_world_positions(&skeleton.rest_pose());
    let p = canon[*mapping.bone_to_joint.get(&parent_b)?];
    let m = canon[*mapping.bone_to_joint.get(&mid_b)?];
    let c = canon[*mapping.bone_to_joint.get(&child_b)?];
    Some(angle_between_deg(m - p, c - m))
}

fn find_cycle_joint(skeleton: &RigSkeleton) -> Option<usize> {
    let n = skeleton.len();
    for start in 0..n {
        let mut seen = BTreeSet::new();
        let mut cur = start;
        while let Some(p) = skeleton.joints[cur].parent {
            if p >= n || p == cur {
                break;
            }
            if !seen.insert(cur) {
                return Some(cur);
            }
            cur = p;
        }
    }
    None
}
