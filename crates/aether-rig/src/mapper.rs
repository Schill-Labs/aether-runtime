//! Hybrid humanoid bone auto-mapper combining naming aliases, hierarchy graph analysis,
//! and anthropometric proportion heuristics with calibrated per-bone and overall confidence scores.
//!
//! Pipeline:
//! 1. **Convention & alias pass**: Detects source convention (Mixamo, UE4/UE5 Mannequin,
//!    Unity Humanoid, Blender Rigify, VRM, Maya HIK, Aether MetaHuman) and resolves exact +
//!    fuzzy bone aliases (including UE5 5-bone spine and Rigify `DEF-spine.001..006` rules).
//! 2. **Hierarchy & proportion pass**: Fills any unmapped core bones (or maps completely
//!    obfuscated skeletons like `Bone_000..Bone_024`) by identifying the structural pelvis hub,
//!    upward spine->head chain, symmetric leg chains, symmetric arm chains, twist bones, and
//!    finger chains using canonical world positions and ancestor/descendant topology.
//! 3. **Verification & confidence pass**: Enforces 1-to-1 bijection and canonical ancestor
//!    consistency, scores anatomical proportions and bilateral symmetry, and produces an
//!    explainable [`AutoMapResult`].

use crate::aliases::{
    detect_source_convention, is_helper_bone_name, lookup_bone_alias, normalize_bone_token,
    RigSourceConvention,
};
use crate::humanoid::{BoneSide, HumanoidBone, HumanoidMapping};
use crate::skeleton::RigSkeleton;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Provenance of how a single canonical bone match was discovered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchSource {
    /// Exact alias match in a known convention table.
    ExactAlias,
    /// Fuzzy keyword + side token name match.
    FuzzyName,
    /// Pure structural hierarchy + proportion heuristic (works even with obfuscated names).
    HierarchyAndProportions,
    /// Name match corroborated by hierarchy and anthropometric proportion checks.
    Hybrid,
}

/// Detailed mapping evidence for one canonical humanoid bone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoneMatchDetail {
    pub joint_index: usize,
    pub joint_name: String,
    pub confidence: f32,
    pub source: MatchSource,
    pub notes: Vec<String>,
}

/// Options controlling automatic humanoid bone mapping.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoMapOptions {
    /// Optional explicit source naming convention override (skips auto-detection if set).
    pub preferred_convention: Option<RigSourceConvention>,
    /// Allow hierarchy + proportion heuristics to infer unnamed or obfuscated bones.
    pub enable_hierarchy_fallback: bool,
    /// Minimum per-bone confidence to accept a match (`0.0..=1.0`).
    pub min_bone_confidence: f32,
}

impl Default for AutoMapOptions {
    fn default() -> Self {
        Self {
            preferred_convention: None,
            enable_hierarchy_fallback: true,
            min_bone_confidence: 0.35,
        }
    }
}

/// Result of [`auto_map_humanoid`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoMapResult {
    pub mapping: HumanoidMapping,
    pub detected_convention: RigSourceConvention,
    pub convention_confidence: f32,
    pub details: BTreeMap<HumanoidBone, BoneMatchDetail>,
    pub overall_confidence: f32,
    pub required_coverage: f32,
    pub optional_coverage: f32,
    pub missing_required: Vec<HumanoidBone>,
    pub unmapped_joints: Vec<usize>,
}

/// Automatically map a [`RigSkeleton`] onto the canonical Aether humanoid bone set
/// using name aliases, hierarchy topology, and body-proportion heuristics.
pub fn auto_map_humanoid(skeleton: &RigSkeleton, options: &AutoMapOptions) -> AutoMapResult {
    if skeleton.is_empty() {
        return AutoMapResult {
            mapping: HumanoidMapping::new(),
            detected_convention: RigSourceConvention::Unknown,
            convention_confidence: 0.0,
            details: BTreeMap::new(),
            overall_confidence: 0.0,
            required_coverage: 0.0,
            optional_coverage: 0.0,
            missing_required: HumanoidBone::REQUIRED.to_vec(),
            unmapped_joints: Vec::new(),
        };
    }

    let (detected_convention, convention_confidence) = match options.preferred_convention {
        Some(c) => (c, 1.0),
        None => detect_source_convention(skeleton),
    };

    let rest_pose = skeleton.rest_pose();
    let canon_pos = skeleton.compute_canonical_world_positions(&rest_pose);

    // Stage 1: Name-based candidates (with UE5 5-bone spine and Rigify awareness).
    let mut best_for_bone: BTreeMap<HumanoidBone, (usize, f32, MatchSource, Vec<String>)> =
        BTreeMap::new();
    let mut used_joints: BTreeSet<usize> = BTreeSet::new();

    // Pre-check UE5 5-bone spine (spine_01..spine_05) so Chest maps to spine_03 and UpperChest to spine_05.
    let has_ue5_five_spine = detected_convention == RigSourceConvention::UnrealMannequin
        && skeleton
            .joints
            .iter()
            .any(|j| normalize_bone_token(&j.name) == "spine05");

    // Collect scored name candidates per bone first, then assign greedily by highest score.
    let mut name_candidates: Vec<(f32, HumanoidBone, usize, MatchSource, String)> = Vec::new();
    for (idx, joint) in skeleton.joints.iter().enumerate() {
        if is_helper_bone_name(&joint.name) {
            continue;
        }
        let tok = normalize_bone_token(&joint.name);
        if has_ue5_five_spine {
            match tok.as_str() {
                "spine01" => {
                    name_candidates.push((
                        1.0,
                        HumanoidBone::Spine,
                        idx,
                        MatchSource::ExactAlias,
                        "UE5 5-bone spine lower".into(),
                    ));
                    continue;
                }
                "spine03" => {
                    name_candidates.push((
                        1.0,
                        HumanoidBone::Chest,
                        idx,
                        MatchSource::ExactAlias,
                        "UE5 5-bone spine mid-chest".into(),
                    ));
                    continue;
                }
                "spine05" => {
                    name_candidates.push((
                        1.0,
                        HumanoidBone::UpperChest,
                        idx,
                        MatchSource::ExactAlias,
                        "UE5 5-bone spine upper-chest".into(),
                    ));
                    continue;
                }
                "spine02" | "spine04" => continue,
                _ => {}
            }
        }

        let pref = if detected_convention != RigSourceConvention::Unknown {
            Some(detected_convention)
        } else {
            None
        };
        if let Some(m) = lookup_bone_alias(&joint.name, pref) {
            // Slight preference for joints closer to expected depth/role when two names alias identically
            let src = if m.exact {
                MatchSource::ExactAlias
            } else {
                MatchSource::FuzzyName
            };
            name_candidates.push((
                m.confidence,
                m.bone,
                idx,
                src,
                format!("alias({:?})", m.convention),
            ));
        }
    }

    // Sort deterministically: highest score first, then canonical bone order, then joint index.
    name_candidates.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });

    for (score, bone, idx, src, note) in name_candidates {
        if score < options.min_bone_confidence {
            continue;
        }
        if best_for_bone.contains_key(&bone) || used_joints.contains(&idx) {
            continue;
        }
        best_for_bone.insert(bone, (idx, score, src, vec![note]));
        used_joints.insert(idx);
    }

    // Verify hierarchy consistency of name-mapped bones; drop clearly inverted name collisions
    // (for instance if a non-humanoid prop bone matched a fuzzy name outside the Hips subtree).
    prune_hierarchy_conflicts(skeleton, &mut best_for_bone, &mut used_joints);

    // Stage 2: Structural hierarchy + anthropometric proportion inference for any unmapped bones.
    if options.enable_hierarchy_fallback {
        infer_missing_by_hierarchy(
            skeleton,
            &canon_pos,
            &mut best_for_bone,
            &mut used_joints,
            options.min_bone_confidence,
        );
    }

    // Stage 3: Corroborate matches against hierarchy + proportions to produce calibrated confidences.
    let mut mapping = HumanoidMapping::new();
    for (&bone, &(idx, _, _, _)) in &best_for_bone {
        mapping.insert(bone, idx);
    }

    let proportion_score = score_anthropometric_proportions(&mapping, &canon_pos);

    let mut details = BTreeMap::new();
    for (&bone, (idx, raw_conf, src, notes)) in &best_for_bone {
        let mut final_conf = *raw_conf;
        let mut final_src = *src;
        let mut final_notes = notes.clone();

        // Check canonical ancestor consistency.
        if let Some((anc_bone, anc_idx)) = mapping.nearest_mapped_ancestor(bone) {
            if skeleton.is_ancestor(anc_idx, *idx) {
                if matches!(final_src, MatchSource::ExactAlias | MatchSource::FuzzyName) {
                    final_src = MatchSource::Hybrid;
                }
                final_conf = (final_conf * 0.92 + 0.08).clamp(0.0, 1.0);
                final_notes.push(format!("descends from {}", anc_bone.canonical_name()));
            } else {
                final_conf *= 0.45;
                final_notes.push(format!(
                    "hierarchy mismatch: expected descendant of {}",
                    anc_bone.canonical_name()
                ));
            }
        }

        // Factor in global proportion plausibility gently.
        final_conf = (final_conf * (0.85 + 0.15 * proportion_score)).clamp(0.0, 1.0);

        details.insert(
            bone,
            BoneMatchDetail {
                joint_index: *idx,
                joint_name: skeleton.joints[*idx].name.clone(),
                confidence: final_conf,
                source: final_src,
                notes: final_notes,
            },
        );
    }

    let missing_required = mapping.missing_required();
    let required_coverage = mapping.required_coverage();
    let optional_coverage = mapping.optional_coverage();

    // Overall confidence: weighted mean of required bone confidences × coverage × proportion score.
    let req_conf_sum: f32 = HumanoidBone::REQUIRED
        .iter()
        .map(|b| details.get(b).map_or(0.0, |d| d.confidence))
        .sum();
    let avg_req_conf = req_conf_sum / HumanoidBone::REQUIRED.len() as f32;
    let overall_confidence = (avg_req_conf * (0.75 + 0.25 * proportion_score)).clamp(0.0, 1.0);

    let mapped_set: BTreeSet<usize> = mapping.bone_to_joint.values().copied().collect();
    let unmapped_joints: Vec<usize> = (0..skeleton.len())
        .filter(|i| !mapped_set.contains(i))
        .collect();

    AutoMapResult {
        mapping,
        detected_convention,
        convention_confidence,
        details,
        overall_confidence,
        required_coverage,
        optional_coverage,
        missing_required,
        unmapped_joints,
    }
}

/// Remove lower-confidence name matches that contradict a mapped ancestor's subtree.
fn prune_hierarchy_conflicts(
    skeleton: &RigSkeleton,
    mapped: &mut BTreeMap<HumanoidBone, (usize, f32, MatchSource, Vec<String>)>,
    used: &mut BTreeSet<usize>,
) {
    // Check in canonical parent-before-child order so ancestors take precedence over bad leaf hits.
    let to_remove: Vec<HumanoidBone> = HumanoidBone::ALL
        .iter()
        .copied()
        .filter(|&bone| {
            let Some(&(idx, conf, _, _)) = mapped.get(&bone) else {
                return false;
            };
            // Only prune low-to-medium confidence fuzzy matches here; exact aliases stay so
            // the validator can flag broken rigs transparently instead of silently dropping them.
            if conf >= 0.90 {
                return false;
            }
            let mut cur = bone.canonical_parent();
            while let Some(anc) = cur {
                if let Some(&(anc_idx, anc_conf, _, _)) = mapped.get(&anc) {
                    if anc_conf > conf && !skeleton.is_ancestor(anc_idx, idx) {
                        return true;
                    }
                    break;
                }
                cur = anc.canonical_parent();
            }
            false
        })
        .collect();

    for bone in to_remove {
        if let Some((idx, _, _, _)) = mapped.remove(&bone) {
            used.remove(&idx);
        }
    }
}

/// Stage 2: Infer unmapped humanoid bones using tree topology, canonical world heights,
/// lateral symmetry, and bone-length proportions.
fn infer_missing_by_hierarchy(
    skeleton: &RigSkeleton,
    canon_pos: &[Vec3],
    mapped: &mut BTreeMap<HumanoidBone, (usize, f32, MatchSource, Vec<String>)>,
    used: &mut BTreeSet<usize>,
    min_conf: f32,
) {
    let n = skeleton.len();
    if n < 5 {
        return;
    }

    let (min_y, max_y) = canon_pos
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.y), hi.max(p.y))
        });
    let height = (max_y - min_y).max(1.0e-4);

    // Determine lateral left-side sign (+1.0 in standard RH Y-up +Z-fwd, or inferred from any named L/R bones).
    let left_x_sign = infer_left_x_sign(mapped, canon_pos);

    // 1. Find or confirm Hips (pelvis hub: ≥ 3 subtrees or 2 downward leg chains + 1 upward torso chain).
    let hips_idx = if let Some(&(idx, _, _, _)) = mapped.get(&HumanoidBone::Hips) {
        idx
    } else {
        let Some(candidate) = find_structural_hips(skeleton, canon_pos, min_y, height, used) else {
            return;
        };
        insert_inferred(
            mapped,
            used,
            HumanoidBone::Hips,
            candidate,
            0.76,
            "structural pelvis hub (3+ subtrees at mid-height)",
            min_conf,
        );
        candidate
    };

    // Optional Root above Hips (if Hips has a parent near ground plane).
    if !mapped.contains_key(&HumanoidBone::Root) {
        if let Some(p) = skeleton.parent(hips_idx) {
            if !used.contains(&p) && (canon_pos[p].y - min_y) <= height * 0.15 {
                insert_inferred(
                    mapped,
                    used,
                    HumanoidBone::Root,
                    p,
                    0.72,
                    "ground-level parent of hips",
                    min_conf,
                );
            }
        }
    }

    // Partition children of Hips into upward torso branch vs left/right downward leg branches.
    let hips_children = skeleton.children(hips_idx);
    let mut leg_candidates: Vec<(usize, f32, f32)> = Vec::new(); // (child, mean_x, min_subtree_y)
    let mut torso_candidate: Option<(usize, f32)> = None; // (child, max_subtree_y)

    for &child in &hips_children {
        if is_helper_bone_name(&skeleton.joints[child].name) {
            continue;
        }
        let sub = collect_subtree(skeleton, child);
        let sub_max_y = sub
            .iter()
            .map(|&i| canon_pos[i].y)
            .fold(f32::NEG_INFINITY, f32::max);
        let sub_min_y = sub
            .iter()
            .map(|&i| canon_pos[i].y)
            .fold(f32::INFINITY, f32::min);
        let mean_x = sub.iter().map(|&i| canon_pos[i].x).sum::<f32>() / sub.len().max(1) as f32;

        // Torso rises well above hips.
        if sub_max_y > canon_pos[hips_idx].y + height * 0.18 {
            if torso_candidate.is_none_or(|(_, prev_y)| sub_max_y > prev_y) {
                torso_candidate = Some((child, sub_max_y));
            }
        } else if sub_min_y < canon_pos[hips_idx].y - height * 0.18 {
            leg_candidates.push((child, mean_x, sub_min_y));
        }
    }

    // 2. Infer legs (Left & Right).
    if leg_candidates.len() >= 2 {
        // Pick the two deepest leg subtrees with opposite lateral X.
        leg_candidates.sort_by(|a, b| a.2.total_cmp(&b.2));
        let mut left_leg_root: Option<usize> = None;
        let mut right_leg_root: Option<usize> = None;
        for &(child, mean_x, _) in &leg_candidates {
            if mean_x * left_x_sign >= 0.0 && left_leg_root.is_none() {
                left_leg_root = Some(child);
            } else if mean_x * left_x_sign < 0.0 && right_leg_root.is_none() {
                right_leg_root = Some(child);
            }
        }
        if let Some(root) = left_leg_root {
            infer_leg_chain(
                skeleton,
                canon_pos,
                root,
                BoneSide::Left,
                mapped,
                used,
                min_conf,
            );
        }
        if let Some(root) = right_leg_root {
            infer_leg_chain(
                skeleton,
                canon_pos,
                root,
                BoneSide::Right,
                mapped,
                used,
                min_conf,
            );
        }
    }

    // 3. Infer Spine -> Chest -> UpperChest -> Neck -> Head and Arm chains from torso subtree.
    if let Some((torso_start, _)) = torso_candidate {
        infer_torso_head_and_arms(
            skeleton,
            canon_pos,
            torso_start,
            left_x_sign,
            height,
            mapped,
            used,
            min_conf,
        );
    }

    // 4. Infer twist bones along mapped primary limbs if still unmapped.
    infer_twist_bones_by_geometry(skeleton, canon_pos, mapped, used, min_conf);

    // 5. Infer fingers branching from LeftHand and RightHand if still unmapped.
    for side in [BoneSide::Left, BoneSide::Right] {
        infer_fingers_by_geometry(
            skeleton,
            canon_pos,
            side,
            left_x_sign,
            mapped,
            used,
            min_conf,
        );
    }
}

fn infer_left_x_sign(
    mapped: &BTreeMap<HumanoidBone, (usize, f32, MatchSource, Vec<String>)>,
    canon_pos: &[Vec3],
) -> f32 {
    let mut votes = 0.0f32;
    for (&bone, &(idx, _, _, _)) in mapped {
        match bone.side() {
            BoneSide::Left => votes += canon_pos[idx].x.signum(),
            BoneSide::Right => votes -= canon_pos[idx].x.signum(),
            BoneSide::Center => {}
        }
    }
    if votes < -0.5 {
        -1.0
    } else {
        // Default in canonical RH Y-up +Z-forward is anatomical left = +X.
        1.0
    }
}

fn find_structural_hips(
    skeleton: &RigSkeleton,
    canon_pos: &[Vec3],
    min_y: f32,
    height: f32,
    used: &BTreeSet<usize>,
) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    for i in 0..skeleton.len() {
        if used.contains(&i) || is_helper_bone_name(&skeleton.joints[i].name) {
            continue;
        }
        let children = skeleton.children(i);
        if children.len() < 3 {
            continue;
        }
        let rel_h = (canon_pos[i].y - min_y) / height;
        if !(0.25..=0.72).contains(&rel_h) {
            continue;
        }
        // Check that it has both a tall upward subtree and at least 2 downward subtrees.
        let mut up_count = 0usize;
        let mut down_count = 0usize;
        for &c in &children {
            let sub = collect_subtree(skeleton, c);
            let sub_max_y = sub
                .iter()
                .map(|&j| canon_pos[j].y)
                .fold(f32::NEG_INFINITY, f32::max);
            let sub_min_y = sub
                .iter()
                .map(|&j| canon_pos[j].y)
                .fold(f32::INFINITY, f32::min);
            if sub_max_y > canon_pos[i].y + height * 0.20 {
                up_count += 1;
            }
            if sub_min_y < canon_pos[i].y - height * 0.20 {
                down_count += 1;
            }
        }
        if up_count >= 1 && down_count >= 2 {
            // Prefer centered (X near 0) and close to ideal hips height (~0.52 of total height).
            let score = 1.0 - (rel_h - 0.52).abs() * 1.5 - (canon_pos[i].x.abs() / height) * 2.0;
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, i));
            }
        }
    }
    best.map(|(_, idx)| idx)
}

fn infer_leg_chain(
    skeleton: &RigSkeleton,
    canon_pos: &[Vec3],
    thigh_root: usize,
    side: BoneSide,
    mapped: &mut BTreeMap<HumanoidBone, (usize, f32, MatchSource, Vec<String>)>,
    used: &mut BTreeSet<usize>,
    min_conf: f32,
) {
    let (upper_b, lower_b, foot_b, toe_b) = match side {
        BoneSide::Left => (
            HumanoidBone::LeftUpperLeg,
            HumanoidBone::LeftLowerLeg,
            HumanoidBone::LeftFoot,
            HumanoidBone::LeftToes,
        ),
        _ => (
            HumanoidBone::RightUpperLeg,
            HumanoidBone::RightLowerLeg,
            HumanoidBone::RightFoot,
            HumanoidBone::RightToes,
        ),
    };

    // Walk the longest non-helper chain down from thigh_root.
    let chain = longest_kinematic_chain(skeleton, canon_pos, thigh_root);
    if chain.len() < 3 {
        return;
    }

    // Filter out tiny zero-length intermediate bones if chain is longer than 4.
    let primary = select_primary_leg_nodes(&chain, canon_pos);
    let slots = [
        (upper_b, primary.first().copied(), "leg chain thigh"),
        (lower_b, primary.get(1).copied(), "leg chain shin"),
        (foot_b, primary.get(2).copied(), "leg chain foot"),
        (toe_b, primary.get(3).copied(), "leg chain toes"),
    ];
    for (bone, opt_idx, note) in slots {
        if !mapped.contains_key(&bone) {
            if let Some(idx) = opt_idx {
                if !used.contains(&idx) {
                    insert_inferred(mapped, used, bone, idx, 0.74, note, min_conf);
                }
            }
        }
    }
}

fn select_primary_leg_nodes(chain: &[usize], canon_pos: &[Vec3]) -> Vec<usize> {
    if chain.len() <= 4 {
        return chain.to_vec();
    }
    // Keep start (thigh), knee (closest to vertical midpoint), foot (lowest Y or inflection to forward),
    // and optional toe (child of foot extending forward).
    let start = chain[0];
    let min_y_idx = chain
        .iter()
        .enumerate()
        .min_by(|(_, &a), (_, &b)| canon_pos[a].y.total_cmp(&canon_pos[b].y))
        .map_or(chain.len() - 1, |(pos, _)| pos);
    let foot_pos = if min_y_idx >= 2 {
        // If last node is a toe slightly lower than ankle, foot is one before it if ankle is near bottom.
        if min_y_idx == chain.len() - 1
            && (canon_pos[chain[min_y_idx - 1]].y - canon_pos[chain[min_y_idx]].y).abs()
                < (canon_pos[start].y - canon_pos[chain[min_y_idx]].y) * 0.16
        {
            min_y_idx - 1
        } else {
            min_y_idx
        }
    } else {
        (chain.len() - 1).min(2)
    };

    let mid_y = 0.5 * (canon_pos[start].y + canon_pos[chain[foot_pos]].y);
    let knee_pos = (1..foot_pos)
        .min_by(|&a, &b| {
            (canon_pos[chain[a]].y - mid_y)
                .abs()
                .total_cmp(&(canon_pos[chain[b]].y - mid_y).abs())
        })
        .unwrap_or(1);

    let mut out = vec![start, chain[knee_pos], chain[foot_pos]];
    if foot_pos + 1 < chain.len() {
        out.push(chain[foot_pos + 1]);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn infer_torso_head_and_arms(
    skeleton: &RigSkeleton,
    canon_pos: &[Vec3],
    torso_start: usize,
    left_x_sign: f32,
    height: f32,
    mapped: &mut BTreeMap<HumanoidBone, (usize, f32, MatchSource, Vec<String>)>,
    used: &mut BTreeSet<usize>,
    min_conf: f32,
) {
    let torso_sub = collect_subtree(skeleton, torso_start);

    // Find highest central joint near X=0 as head apex candidate.
    let head_leaf = torso_sub
        .iter()
        .copied()
        .filter(|&i| !is_helper_bone_name(&skeleton.joints[i].name))
        .filter(|&i| canon_pos[i].x.abs() < height * 0.18)
        .max_by(|&a, &b| canon_pos[a].y.total_cmp(&canon_pos[b].y));

    let Some(head_tip) = head_leaf else {
        return;
    };

    let Some(axial_chain) = skeleton.chain_between(torso_start, head_tip) else {
        return;
    };

    // Find the chest/shoulder hub along the axial chain: the joint that branches into >= 2 lateral arm subtrees.
    let mut shoulder_hub_pos: Option<usize> = None;
    let mut left_arm_root: Option<usize> = None;
    let mut right_arm_root: Option<usize> = None;

    for (pos_in_chain, &node) in axial_chain.iter().enumerate() {
        let next_axial = axial_chain.get(pos_in_chain + 1).copied();
        let side_branches: Vec<(usize, f32, f32)> = skeleton
            .children(node)
            .into_iter()
            .filter(|&c| Some(c) != next_axial && !is_helper_bone_name(&skeleton.joints[c].name))
            .filter_map(|c| {
                let sub = collect_subtree(skeleton, c);
                let max_abs_x = sub
                    .iter()
                    .map(|&j| canon_pos[j].x.abs())
                    .fold(0.0f32, f32::max);
                if max_abs_x < height * 0.12 {
                    return None;
                }
                let mean_x =
                    sub.iter().map(|&j| canon_pos[j].x).sum::<f32>() / sub.len().max(1) as f32;
                Some((c, mean_x, max_abs_x))
            })
            .collect();

        if side_branches.len() >= 2 {
            let mut l_cand: Option<(usize, f32)> = None;
            let mut r_cand: Option<(usize, f32)> = None;
            for (c, mean_x, reach_x) in side_branches {
                if mean_x * left_x_sign >= 0.0 {
                    if l_cand.is_none_or(|(_, r)| reach_x > r) {
                        l_cand = Some((c, reach_x));
                    }
                } else if r_cand.is_none_or(|(_, r)| reach_x > r) {
                    r_cand = Some((c, reach_x));
                }
            }
            if let (Some((l, _)), Some((r, _))) = (l_cand, r_cand) {
                shoulder_hub_pos = Some(pos_in_chain);
                left_arm_root = Some(l);
                right_arm_root = Some(r);
            }
        }
    }

    // Assign spine/chest/upper_chest below/at shoulder hub, and neck/head above shoulder hub.
    let hub_idx_in_chain = shoulder_hub_pos.unwrap_or(axial_chain.len().saturating_sub(2));
    let spine_segment = &axial_chain[..=hub_idx_in_chain.min(axial_chain.len() - 1)];
    let neck_head_segment = if hub_idx_in_chain + 1 < axial_chain.len() {
        &axial_chain[hub_idx_in_chain + 1..]
    } else {
        &[]
    };

    if !spine_segment.is_empty() && !mapped.contains_key(&HumanoidBone::Spine) {
        let idx = spine_segment[0];
        if !used.contains(&idx) {
            insert_inferred(
                mapped,
                used,
                HumanoidBone::Spine,
                idx,
                0.76,
                "lower axial torso chain",
                min_conf,
            );
        }
    }
    if spine_segment.len() >= 3 {
        let mid = spine_segment[spine_segment.len() / 2];
        let top = *spine_segment.last().unwrap();
        if !mapped.contains_key(&HumanoidBone::Chest) && !used.contains(&mid) {
            insert_inferred(
                mapped,
                used,
                HumanoidBone::Chest,
                mid,
                0.72,
                "mid axial torso chain",
                min_conf,
            );
        }
        if !mapped.contains_key(&HumanoidBone::UpperChest) && !used.contains(&top) {
            insert_inferred(
                mapped,
                used,
                HumanoidBone::UpperChest,
                top,
                0.74,
                "shoulder-branching upper chest",
                min_conf,
            );
        }
    } else if spine_segment.len() == 2 {
        let top = spine_segment[1];
        if !mapped.contains_key(&HumanoidBone::Chest) && !used.contains(&top) {
            insert_inferred(
                mapped,
                used,
                HumanoidBone::Chest,
                top,
                0.73,
                "shoulder-branching chest",
                min_conf,
            );
        }
    }

    // Assign Neck / Head from above shoulder hub.
    match neck_head_segment.len() {
        0 => {}
        1 => {
            let h = neck_head_segment[0];
            if !mapped.contains_key(&HumanoidBone::Head) && !used.contains(&h) {
                insert_inferred(
                    mapped,
                    used,
                    HumanoidBone::Head,
                    h,
                    0.75,
                    "top axial head joint",
                    min_conf,
                );
            }
        }
        2 => {
            let nk = neck_head_segment[0];
            let hd = neck_head_segment[1];
            if !mapped.contains_key(&HumanoidBone::Neck) && !used.contains(&nk) {
                insert_inferred(
                    mapped,
                    used,
                    HumanoidBone::Neck,
                    nk,
                    0.74,
                    "axial neck joint above chest",
                    min_conf,
                );
            }
            if !mapped.contains_key(&HumanoidBone::Head) && !used.contains(&hd) {
                insert_inferred(
                    mapped,
                    used,
                    HumanoidBone::Head,
                    hd,
                    0.76,
                    "axial head joint above neck",
                    min_conf,
                );
            }
        }
        _ => {
            let nk = neck_head_segment[0];
            let hd = *neck_head_segment.last().unwrap();
            if !mapped.contains_key(&HumanoidBone::Neck) && !used.contains(&nk) {
                insert_inferred(
                    mapped,
                    used,
                    HumanoidBone::Neck,
                    nk,
                    0.72,
                    "lower neck joint above chest",
                    min_conf,
                );
            }
            if !mapped.contains_key(&HumanoidBone::Head) && !used.contains(&hd) {
                insert_inferred(
                    mapped,
                    used,
                    HumanoidBone::Head,
                    hd,
                    0.75,
                    "top axial head joint",
                    min_conf,
                );
            }
        }
    }

    // Infer Left & Right Arms.
    if let Some(l_root) = left_arm_root {
        infer_arm_chain(
            skeleton,
            canon_pos,
            l_root,
            BoneSide::Left,
            mapped,
            used,
            min_conf,
        );
    }
    if let Some(r_root) = right_arm_root {
        infer_arm_chain(
            skeleton,
            canon_pos,
            r_root,
            BoneSide::Right,
            mapped,
            used,
            min_conf,
        );
    }
}

fn infer_arm_chain(
    skeleton: &RigSkeleton,
    canon_pos: &[Vec3],
    arm_root: usize,
    side: BoneSide,
    mapped: &mut BTreeMap<HumanoidBone, (usize, f32, MatchSource, Vec<String>)>,
    used: &mut BTreeSet<usize>,
    min_conf: f32,
) {
    let (clav_b, upper_b, lower_b, hand_b) = match side {
        BoneSide::Left => (
            HumanoidBone::LeftShoulder,
            HumanoidBone::LeftUpperArm,
            HumanoidBone::LeftLowerArm,
            HumanoidBone::LeftHand,
        ),
        _ => (
            HumanoidBone::RightShoulder,
            HumanoidBone::RightUpperArm,
            HumanoidBone::RightLowerArm,
            HumanoidBone::RightHand,
        ),
    };

    // Walk along the main arm until the hand (a joint that branches into >= 2 finger chains, or chain end).
    let mut arm_nodes = vec![arm_root];
    let mut cur = arm_root;
    for _ in 0..8 {
        let valid_children: Vec<usize> = skeleton
            .children(cur)
            .into_iter()
            .filter(|&c| !is_helper_bone_name(&skeleton.joints[c].name))
            .collect();
        if valid_children.is_empty() {
            break;
        }
        // If this node branches into >= 3 finger-like chains (or >= 2 short chains after >= 3 nodes),
        // we have reached the hand!
        let deep_branches = valid_children
            .iter()
            .filter(|&&c| max_subtree_depth(skeleton, c) >= 1)
            .count();
        if arm_nodes.len() >= 3 && (valid_children.len() >= 3 || deep_branches >= 2) {
            break;
        }
        // Pick the child that leads to the furthest distal point (skipping leaf twist children).
        let next = valid_children
            .into_iter()
            .max_by(|&a, &b| {
                let da = max_subtree_extent(skeleton, canon_pos, a, canon_pos[arm_root]);
                let db = max_subtree_extent(skeleton, canon_pos, b, canon_pos[arm_root]);
                da.total_cmp(&db)
            })
            .unwrap();
        arm_nodes.push(next);
        cur = next;
    }

    if arm_nodes.len() < 3 {
        return;
    }

    let (clav, upper, lower, hand) = if arm_nodes.len() == 3 {
        (None, arm_nodes[0], arm_nodes[1], arm_nodes[2])
    } else {
        // 4+ nodes: node 0 is Clavicle, node 1 is UpperArm, last is Hand, elbow is best mid-node.
        let h = *arm_nodes.last().unwrap();
        let u = arm_nodes[1];
        let mid_idx = if arm_nodes.len() == 4 {
            arm_nodes[2]
        } else {
            let mid_pt = (canon_pos[u] + canon_pos[h]) * 0.5;
            arm_nodes[2..arm_nodes.len() - 1]
                .iter()
                .copied()
                .min_by(|&a, &b| {
                    canon_pos[a]
                        .distance_squared(mid_pt)
                        .total_cmp(&canon_pos[b].distance_squared(mid_pt))
                })
                .unwrap_or(arm_nodes[2])
        };
        (Some(arm_nodes[0]), u, mid_idx, h)
    };

    if let Some(c) = clav {
        if !mapped.contains_key(&clav_b) && !used.contains(&c) {
            insert_inferred(
                mapped,
                used,
                clav_b,
                c,
                0.72,
                "arm chain clavicle",
                min_conf,
            );
        }
    }
    for (bone, idx, note) in [
        (upper_b, upper, "arm chain upper arm"),
        (lower_b, lower, "arm chain forearm"),
        (hand_b, hand, "arm chain hand"),
    ] {
        if !mapped.contains_key(&bone) && !used.contains(&idx) {
            insert_inferred(mapped, used, bone, idx, 0.74, note, min_conf);
        }
    }
}

/// Detect unmapped twist/roll helper bones positioned along mapped upper/lower limb segments.
fn infer_twist_bones_by_geometry(
    skeleton: &RigSkeleton,
    canon_pos: &[Vec3],
    mapped: &mut BTreeMap<HumanoidBone, (usize, f32, MatchSource, Vec<String>)>,
    used: &mut BTreeSet<usize>,
    min_conf: f32,
) {
    let pairs = [
        (
            HumanoidBone::LeftUpperArm,
            HumanoidBone::LeftLowerArm,
            HumanoidBone::LeftUpperArmTwist,
        ),
        (
            HumanoidBone::LeftLowerArm,
            HumanoidBone::LeftHand,
            HumanoidBone::LeftLowerArmTwist,
        ),
        (
            HumanoidBone::RightUpperArm,
            HumanoidBone::RightLowerArm,
            HumanoidBone::RightUpperArmTwist,
        ),
        (
            HumanoidBone::RightLowerArm,
            HumanoidBone::RightHand,
            HumanoidBone::RightLowerArmTwist,
        ),
        (
            HumanoidBone::LeftUpperLeg,
            HumanoidBone::LeftLowerLeg,
            HumanoidBone::LeftUpperLegTwist,
        ),
        (
            HumanoidBone::LeftLowerLeg,
            HumanoidBone::LeftFoot,
            HumanoidBone::LeftLowerLegTwist,
        ),
        (
            HumanoidBone::RightUpperLeg,
            HumanoidBone::RightLowerLeg,
            HumanoidBone::RightUpperLegTwist,
        ),
        (
            HumanoidBone::RightLowerLeg,
            HumanoidBone::RightFoot,
            HumanoidBone::RightLowerLegTwist,
        ),
    ];

    for (start_b, end_b, twist_b) in pairs {
        if mapped.contains_key(&twist_b) {
            continue;
        }
        let (Some(&(s_idx, _, _, _)), Some(&(e_idx, _, _, _))) =
            (mapped.get(&start_b), mapped.get(&end_b))
        else {
            continue;
        };
        let seg = canon_pos[e_idx] - canon_pos[s_idx];
        let seg_len = seg.length();
        if seg_len < 1.0e-3 {
            continue;
        }
        let dir = seg / seg_len;
        // Look at unmapped direct leaf children of s_idx that sit collinearly along s_idx -> e_idx.
        for c in skeleton.children(s_idx) {
            if used.contains(&c) || is_helper_bone_name(&skeleton.joints[c].name) {
                continue;
            }
            if !skeleton.children(c).is_empty() {
                continue;
            }
            let rel = canon_pos[c] - canon_pos[s_idx];
            let along = rel.dot(dir);
            let perp = (rel - dir * along).length();
            if along >= -seg_len * 0.05 && along <= seg_len * 0.95 && perp <= seg_len * 0.08 {
                insert_inferred(
                    mapped,
                    used,
                    twist_b,
                    c,
                    0.66,
                    "collinear limb leaf twist joint",
                    min_conf,
                );
                break;
            }
        }
    }
}

/// Infer 3-segment finger chains branching off a mapped Hand bone when names are absent.
fn infer_fingers_by_geometry(
    skeleton: &RigSkeleton,
    canon_pos: &[Vec3],
    side: BoneSide,
    _left_x_sign: f32,
    mapped: &mut BTreeMap<HumanoidBone, (usize, f32, MatchSource, Vec<String>)>,
    used: &mut BTreeSet<usize>,
    min_conf: f32,
) {
    let hand_bone = match side {
        BoneSide::Left => HumanoidBone::LeftHand,
        BoneSide::Right => HumanoidBone::RightHand,
        BoneSide::Center => return,
    };
    let Some(&(hand_idx, _, _, _)) = mapped.get(&hand_bone) else {
        return;
    };

    // Collect unmapped 3-bone chains under hand_idx.
    let mut chains: Vec<Vec<usize>> = Vec::new();
    for c in skeleton.children(hand_idx) {
        if used.contains(&c) || is_helper_bone_name(&skeleton.joints[c].name) {
            continue;
        }
        let ch = longest_kinematic_chain(skeleton, canon_pos, c);
        if ch.len() >= 3 {
            // If there is a 4-bone chain with metacarpal, take the last 3 phalanges.
            let slice = if ch.len() >= 4 {
                ch[ch.len() - 3..].to_vec()
            } else {
                ch[..3].to_vec()
            };
            if slice.iter().all(|i| !used.contains(i)) {
                chains.push(slice);
            }
        }
    }

    if chains.len() != 5 {
        return;
    }

    // Order the 5 chains from thumb (+Z forward in canonical T-pose) to little (-Z backward).
    chains.sort_by(|a, b| canon_pos[b[0]].z.total_cmp(&canon_pos[a[0]].z));

    let slots = match side {
        BoneSide::Left => [
            [
                HumanoidBone::LeftThumbProximal,
                HumanoidBone::LeftThumbIntermediate,
                HumanoidBone::LeftThumbDistal,
            ],
            [
                HumanoidBone::LeftIndexProximal,
                HumanoidBone::LeftIndexIntermediate,
                HumanoidBone::LeftIndexDistal,
            ],
            [
                HumanoidBone::LeftMiddleProximal,
                HumanoidBone::LeftMiddleIntermediate,
                HumanoidBone::LeftMiddleDistal,
            ],
            [
                HumanoidBone::LeftRingProximal,
                HumanoidBone::LeftRingIntermediate,
                HumanoidBone::LeftRingDistal,
            ],
            [
                HumanoidBone::LeftLittleProximal,
                HumanoidBone::LeftLittleIntermediate,
                HumanoidBone::LeftLittleDistal,
            ],
        ],
        _ => [
            [
                HumanoidBone::RightThumbProximal,
                HumanoidBone::RightThumbIntermediate,
                HumanoidBone::RightThumbDistal,
            ],
            [
                HumanoidBone::RightIndexProximal,
                HumanoidBone::RightIndexIntermediate,
                HumanoidBone::RightIndexDistal,
            ],
            [
                HumanoidBone::RightMiddleProximal,
                HumanoidBone::RightMiddleIntermediate,
                HumanoidBone::RightMiddleDistal,
            ],
            [
                HumanoidBone::RightRingProximal,
                HumanoidBone::RightRingIntermediate,
                HumanoidBone::RightRingDistal,
            ],
            [
                HumanoidBone::RightLittleProximal,
                HumanoidBone::RightLittleIntermediate,
                HumanoidBone::RightLittleDistal,
            ],
        ],
    };

    for (finger_slots, chain) in slots.iter().zip(chains.iter()) {
        for (&bone, &idx) in finger_slots.iter().zip(chain.iter()) {
            if !mapped.contains_key(&bone) && !used.contains(&idx) {
                insert_inferred(
                    mapped,
                    used,
                    bone,
                    idx,
                    0.65,
                    "5-finger geometric order from hand",
                    min_conf,
                );
            }
        }
    }
}

fn insert_inferred(
    mapped: &mut BTreeMap<HumanoidBone, (usize, f32, MatchSource, Vec<String>)>,
    used: &mut BTreeSet<usize>,
    bone: HumanoidBone,
    idx: usize,
    conf: f32,
    note: &str,
    min_conf: f32,
) {
    if conf < min_conf || mapped.contains_key(&bone) || used.contains(&idx) {
        return;
    }
    mapped.insert(
        bone,
        (
            idx,
            conf,
            MatchSource::HierarchyAndProportions,
            vec![note.to_string()],
        ),
    );
    used.insert(idx);
}

fn collect_subtree(skeleton: &RigSkeleton, root: usize) -> Vec<usize> {
    let mut visited = BTreeSet::new();
    let mut stack = vec![root];
    let mut out = Vec::new();
    while let Some(u) = stack.pop() {
        if !visited.insert(u) {
            continue;
        }
        out.push(u);
        for c in skeleton.children(u) {
            stack.push(c);
        }
    }
    out
}

fn max_subtree_depth(skeleton: &RigSkeleton, root: usize) -> usize {
    let mut stack = vec![(root, 0usize)];
    let mut visited = BTreeSet::new();
    let mut best = 0usize;
    while let Some((u, d)) = stack.pop() {
        if !visited.insert(u) {
            continue;
        }
        best = best.max(d);
        for c in skeleton.children(u) {
            stack.push((c, d + 1));
        }
    }
    best
}

fn max_subtree_extent(
    skeleton: &RigSkeleton,
    canon_pos: &[Vec3],
    root: usize,
    origin: Vec3,
) -> f32 {
    collect_subtree(skeleton, root)
        .into_iter()
        .map(|i| canon_pos[i].distance(origin))
        .fold(0.0f32, f32::max)
}

fn longest_kinematic_chain(skeleton: &RigSkeleton, canon_pos: &[Vec3], start: usize) -> Vec<usize> {
    let mut chain = vec![start];
    let mut cur = start;
    let mut seen = BTreeSet::new();
    seen.insert(start);
    for _ in 0..16 {
        let children: Vec<usize> = skeleton
            .children(cur)
            .into_iter()
            .filter(|&c| !seen.contains(&c) && !is_helper_bone_name(&skeleton.joints[c].name))
            .collect();
        if children.is_empty() {
            break;
        }
        let next = children
            .into_iter()
            .max_by(|&a, &b| {
                max_subtree_depth(skeleton, a)
                    .cmp(&max_subtree_depth(skeleton, b))
                    .then_with(|| {
                        let ea = max_subtree_extent(skeleton, canon_pos, a, canon_pos[start]);
                        let eb = max_subtree_extent(skeleton, canon_pos, b, canon_pos[start]);
                        ea.total_cmp(&eb)
                    })
            })
            .unwrap();
        seen.insert(next);
        chain.push(next);
        cur = next;
    }
    chain
}

/// Score anthropometric proportion sanity in `[0.0, 1.0]` for confidence calibration.
fn score_anthropometric_proportions(mapping: &HumanoidMapping, canon_pos: &[Vec3]) -> f32 {
    let mut checks = 0u32;
    let mut passed = 0u32;

    let pos = |b: HumanoidBone| mapping.get(b).map(|i| canon_pos[i]);

    // Vertical ordering checks
    if let (Some(h), Some(hd)) = (pos(HumanoidBone::Hips), pos(HumanoidBone::Head)) {
        checks += 1;
        if hd.y > h.y {
            passed += 1;
        }
    }
    if let (Some(h), Some(sp)) = (pos(HumanoidBone::Hips), pos(HumanoidBone::Spine)) {
        checks += 1;
        if sp.y >= h.y - 0.05 {
            passed += 1;
        }
    }
    for (u, l, f) in [
        (
            HumanoidBone::LeftUpperLeg,
            HumanoidBone::LeftLowerLeg,
            HumanoidBone::LeftFoot,
        ),
        (
            HumanoidBone::RightUpperLeg,
            HumanoidBone::RightLowerLeg,
            HumanoidBone::RightFoot,
        ),
    ] {
        if let (Some(pu), Some(pl), Some(pf)) = (pos(u), pos(l), pos(f)) {
            checks += 1;
            if pu.y > pl.y && pl.y > pf.y {
                passed += 1;
            }
            let d1 = pu.distance(pl);
            let d2 = pl.distance(pf);
            if d1 > 1e-4 && d2 > 1e-4 {
                checks += 1;
                let ratio = d1 / d2;
                if (0.55..=1.85).contains(&ratio) {
                    passed += 1;
                }
            }
        }
    }

    // Arm bilateral symmetry check
    if let (Some(lu), Some(ll), Some(lh), Some(ru), Some(rl), Some(rh)) = (
        pos(HumanoidBone::LeftUpperArm),
        pos(HumanoidBone::LeftLowerArm),
        pos(HumanoidBone::LeftHand),
        pos(HumanoidBone::RightUpperArm),
        pos(HumanoidBone::RightLowerArm),
        pos(HumanoidBone::RightHand),
    ) {
        let len_l = lu.distance(ll) + ll.distance(lh);
        let len_r = ru.distance(rl) + rl.distance(rh);
        if len_l > 1e-4 && len_r > 1e-4 {
            checks += 1;
            let asym = (len_l - len_r).abs() / len_l.max(len_r);
            if asym <= 0.15 {
                passed += 1;
            }
        }
        // Opposite sides of sagittal plane
        checks += 1;
        if lh.x * rh.x < 0.0 {
            passed += 1;
        }
    }

    if checks == 0 {
        0.5
    } else {
        passed as f32 / checks as f32
    }
}
