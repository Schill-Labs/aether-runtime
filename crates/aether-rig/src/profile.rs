//! Portable JSON rig-profile format (`aether.rig.profile.v1`).
//!
//! Stores a character rig's canonical bone mapping (by bone name so profiles survive re-exports
//! with reordered joint arrays), rest/retarget pose specification and per-joint overrides,
//! biomechanical joint limits, twist-bone rules, per-chain overrides, root motion config, and
//! foot-lock config.

use crate::aliases::RigSourceConvention;
use crate::humanoid::{HumanoidBone, HumanoidChain, HumanoidMapping, JointLimit};
use crate::mapper::AutoMapResult;
use crate::math::{AxisConvention, Transform};
use crate::pose::{analyze_rest_pose, RestPoseKind, TargetRestPose};
use crate::retarget::{
    infer_twist_rules, ChainRetargetConfig, FootLockConfig, RetargetConfig, RootMotionConfig,
    TwistBoneConfig, TwistMode,
};
use crate::skeleton::{RigPose, RigSkeleton};
use aether_diag::{codes, Diagnostic};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Schema version identifier for serialized [`RigProfile`] documents.
pub const RIG_PROFILE_SCHEMA: &str = "aether.rig.profile.v1";

/// Serializable rest/retarget pose configuration inside a [`RigProfile`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RetargetPoseProfile {
    /// Detected or authored rest-pose silhouette (`t_pose`, `a_pose`, etc.).
    pub detected_kind: RestPoseKind,
    /// Optional canonical pose to normalize into during retargeting (`CanonicalTPose` by default).
    pub normalize_target: Option<TargetRestPose>,
    /// Optional explicit per-joint local rest/retarget pose overrides keyed by skeleton bone name.
    pub joint_overrides: BTreeMap<String, Transform>,
}

/// Name-keyed portable twist bone rule inside a [`RigProfile`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TwistBoneProfile {
    pub twist_bone: String,
    pub driver_bone: String,
    pub local_twist_axis: Vec3,
    pub weight: f32,
    pub mode: TwistMode,
}

/// Portable JSON rig profile (`aether.rig.profile.v1`) combining mapping + pose + limits + twist/chain config.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RigProfile {
    pub schema: String,
    pub name: String,
    pub source_convention: RigSourceConvention,
    pub axis: AxisConvention,
    /// Canonical humanoid bone -> skeleton joint name.
    pub mapping: BTreeMap<HumanoidBone, String>,
    pub pose: RetargetPoseProfile,
    pub joint_limits: BTreeMap<HumanoidBone, JointLimit>,
    pub twist_bones: Vec<TwistBoneProfile>,
    pub chain_overrides: BTreeMap<HumanoidChain, ChainRetargetConfig>,
    pub root_motion: RootMotionConfig,
    pub foot_lock: FootLockConfig,
}

impl RigProfile {
    /// Construct a [`RigProfile`] from an [`AutoMapResult`] and [`RigSkeleton`], populating
    /// default biomechanical joint limits, detected rest pose, and inferred twist-bone rules.
    pub fn from_auto_map(skeleton: &RigSkeleton, auto: &AutoMapResult) -> Self {
        let mut mapping = BTreeMap::new();
        for (&bone, &idx) in &auto.mapping.bone_to_joint {
            if let Some(j) = skeleton.joints.get(idx) {
                mapping.insert(bone, j.name.clone());
            }
        }

        let rest_analysis = analyze_rest_pose(skeleton, &auto.mapping);
        let twist_rules = infer_twist_rules(skeleton, &auto.mapping, 0.5, 0.5);
        let twist_bones = twist_rules
            .into_iter()
            .filter_map(|r| {
                let tb = skeleton.joints.get(r.twist_joint)?.name.clone();
                let db = skeleton.joints.get(r.driver_joint)?.name.clone();
                Some(TwistBoneProfile {
                    twist_bone: tb,
                    driver_bone: db,
                    local_twist_axis: r.local_twist_axis,
                    weight: r.weight,
                    mode: r.mode,
                })
            })
            .collect();

        Self {
            schema: RIG_PROFILE_SCHEMA.to_string(),
            name: skeleton.name.clone(),
            source_convention: auto.detected_convention,
            axis: skeleton.axis,
            mapping,
            pose: RetargetPoseProfile {
                detected_kind: rest_analysis.kind,
                normalize_target: Some(TargetRestPose::CanonicalTPose),
                joint_overrides: BTreeMap::new(),
            },
            joint_limits: auto.mapping.default_joint_limits(),
            twist_bones,
            chain_overrides: BTreeMap::new(),
            root_motion: RootMotionConfig::default(),
            foot_lock: FootLockConfig::default(),
        }
    }

    /// Resolve name-keyed mapping entries against `skeleton`, returning `(mapping, unresolved_bones)`.
    pub fn resolve_mapping(
        &self,
        skeleton: &RigSkeleton,
    ) -> (HumanoidMapping, Vec<(HumanoidBone, String)>) {
        let mut mapping = HumanoidMapping::new();
        let mut unresolved = Vec::new();
        for (&bone, name) in &self.mapping {
            if let Some(idx) = skeleton
                .find_joint(name)
                .or_else(|| skeleton.find_joint_ignore_ascii_case(name))
            {
                mapping.insert(bone, idx);
            } else {
                unresolved.push((bone, name.clone()));
            }
        }
        (mapping, unresolved)
    }

    /// Resolve name-keyed twist-bone rules into index-based [`TwistBoneConfig`]s for `skeleton`.
    pub fn resolve_twist_rules(&self, skeleton: &RigSkeleton) -> Vec<TwistBoneConfig> {
        self.twist_bones
            .iter()
            .filter_map(|tb| {
                let twist_joint = skeleton
                    .find_joint(&tb.twist_bone)
                    .or_else(|| skeleton.find_joint_ignore_ascii_case(&tb.twist_bone))?;
                let driver_joint = skeleton
                    .find_joint(&tb.driver_bone)
                    .or_else(|| skeleton.find_joint_ignore_ascii_case(&tb.driver_bone))?;
                Some(TwistBoneConfig {
                    twist_joint,
                    driver_joint,
                    local_twist_axis: tb.local_twist_axis,
                    weight: tb.weight,
                    mode: tb.mode,
                })
            })
            .collect()
    }

    /// Build a custom retarget reference [`RigPose`] applying `pose.joint_overrides` onto
    /// `skeleton.rest_pose()`, or `None` if no explicit joint overrides are configured.
    pub fn resolve_reference_pose_override(&self, skeleton: &RigSkeleton) -> Option<RigPose> {
        if self.pose.joint_overrides.is_empty() {
            return None;
        }
        let mut pose = skeleton.rest_pose();
        for (name, &tf) in &self.pose.joint_overrides {
            if let Some(idx) = skeleton
                .find_joint(name)
                .or_else(|| skeleton.find_joint_ignore_ascii_case(name))
            {
                pose.locals[idx] = tf;
            }
        }
        Some(pose)
    }

    /// Convert this target rig profile into a [`RetargetConfig`] ready for [`crate::retarget::HumanoidRetargeter`].
    pub fn to_target_retarget_config(&self, target_skeleton: &RigSkeleton) -> RetargetConfig {
        let mut cfg = RetargetConfig {
            auto_normalize_pose: self.pose.normalize_target,
            source_reference_pose: None,
            target_reference_pose: self.resolve_reference_pose_override(target_skeleton),
            root_motion: self.root_motion,
            chain_overrides: self.chain_overrides.clone(),
            target_joint_limits: self.joint_limits.clone(),
            foot_lock: self.foot_lock,
            ..Default::default()
        };
        let resolved_twists = self.resolve_twist_rules(target_skeleton);
        if !resolved_twists.is_empty() {
            cfg.twist_handling.explicit_rules = resolved_twists;
        }
        cfg
    }

    /// Serialize to deterministic pretty JSON with trailing newline.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        let mut s = serde_json::to_string_pretty(self)?;
        s.push('\n');
        Ok(s)
    }

    /// Parse and schema-validate a JSON rig profile, returning a coded `AE-RIG-0019` diagnostic on error.
    pub fn from_json_str(json: &str) -> Result<Self, Box<Diagnostic>> {
        let profile: Self = serde_json::from_str(json).map_err(|err| {
            Box::new(
                Diagnostic::new(
                    &codes::RIG_PROFILE_SCHEMA,
                    format!("failed to parse rig profile JSON: {err}"),
                )
                .with_span("rig_profile"),
            )
        })?;
        if profile.schema != RIG_PROFILE_SCHEMA {
            return Err(Box::new(
                Diagnostic::new(
                    &codes::RIG_PROFILE_SCHEMA,
                    format!(
                        "unsupported rig profile schema '{}' (expected '{}')",
                        profile.schema, RIG_PROFILE_SCHEMA
                    ),
                )
                .with_span("rig_profile.schema"),
            ));
        }
        Ok(profile)
    }
}
