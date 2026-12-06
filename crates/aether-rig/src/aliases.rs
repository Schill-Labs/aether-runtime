//! Naming-alias tables and source-convention detection for major AAA character rigs:
//!
//! - **Aether Canonical** (`hips`, `spine`, `left_upper_arm`, ...)
//! - **Mixamo** (`mixamorig:Hips`, `mixamorig:LeftUpLeg`, `mixamorig:LeftHandThumb1`, ...)
//! - **Unreal Engine 4 / 5 Mannequin** (Manny/Quinn: `root`, `pelvis`, `spine_01..05`,
//!   `clavicle_l`, `upperarm_l`, `lowerarm_twist_01_l`, `ball_l`, `thumb_01_l`, ...)
//! - **Unity Humanoid / Mecanim** (`Hips`, `UpperChest`, `LeftUpperArm`, `LeftThumbProximal`, ...)
//! - **Blender Rigify** (`DEF-spine`..`DEF-spine.006`, `DEF-upper_arm.L`, `DEF-upper_arm.L.001`,
//!   `DEF-f_index.01.L`, ...)
//! - **VRM 1.0 & 0.x** (`hips`, `leftThumbMetacarpal`, `J_Bip_C_Hips`, `J_Bip_L_UpperArm`, ...)
//! - **Maya HumanIK (HIK)** (`Reference`, `Hips`, `LeftArmRoll`, `LeftForeArmRoll`, `LeftUpLegRoll`, ...)
//! - **Aether MetaHuman** (`Pelvis`, `Spine01..03`, `Clavicle_L`, `Calf_L`, ...)

use crate::humanoid::{BoneSide, HumanoidBone};
use crate::skeleton::RigSkeleton;
use serde::{Deserialize, Serialize};

/// Known source rig naming convention.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum RigSourceConvention {
    Canonical,
    Mixamo,
    UnrealMannequin,
    UnityHumanoid,
    BlenderRigify,
    Vrm,
    MayaHik,
    AetherMetaHuman,
    #[default]
    Unknown,
}

impl RigSourceConvention {
    pub const KNOWN: [Self; 8] = [
        Self::Canonical,
        Self::Mixamo,
        Self::UnrealMannequin,
        Self::UnityHumanoid,
        Self::BlenderRigify,
        Self::Vrm,
        Self::MayaHik,
        Self::AetherMetaHuman,
    ];
}

/// One alias table entry mapping a normalized name token to a canonical [`HumanoidBone`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoneAlias {
    pub alias: &'static str,
    pub bone: HumanoidBone,
}

/// Result of matching a raw bone name against alias tables or fuzzy token rules.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AliasMatch {
    pub bone: HumanoidBone,
    pub confidence: f32,
    pub convention: RigSourceConvention,
    pub exact: bool,
}

/// Strip common DCC/namespace prefixes (`mixamorig:`, `Armature|`, `Bip01_`, etc.)
/// while preserving Rigify `DEF-` markers when `keep_rigify_prefix` is true.
pub fn strip_namespace_prefix(raw: &str, keep_rigify_prefix: bool) -> String {
    let mut s = raw.trim();
    // Strip Maya/FBX/Mixamo namespace before last ':' or '|'
    if let Some(idx) = s.rfind(':') {
        s = &s[idx + 1..];
    }
    if let Some(idx) = s.rfind('|') {
        s = &s[idx + 1..];
    }
    let lower = s.to_ascii_lowercase();
    if keep_rigify_prefix && lower.starts_with("def-") {
        return lower;
    }
    for prefix in [
        "mixamorig_",
        "mixamorig",
        "armature_",
        "valvebiped.bip01_",
        "valvebiped_",
        "bip01_",
        "bip001_",
        "cc_base_",
        "j_bip_",
        "def-",
        "def_",
        "jnt_",
        "bn_",
        "sk_",
    ] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    lower
}

/// Normalize a bone name to lowercase ASCII alphanumeric characters after stripping namespaces.
pub fn normalize_bone_token(raw: &str) -> String {
    strip_namespace_prefix(raw, false)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

/// True if `raw` clearly names a non-deforming helper, control, IK target, end-site, or socket bone
/// that should not steal a canonical humanoid slot.
pub fn is_helper_bone_name(raw: &str) -> bool {
    let trimmed = raw.trim().to_ascii_lowercase();
    let stripped = if let Some(idx) = trimmed.rfind(':') {
        &trimmed[idx + 1..]
    } else {
        trimmed.as_str()
    };
    let stripped = if let Some(idx) = stripped.rfind('|') {
        &stripped[idx + 1..]
    } else {
        stripped
    };

    if stripped.starts_with("ik_")
        || stripped.starts_with("ik.")
        || stripped.starts_with("mch-")
        || stripped.starts_with("org-")
        || stripped.starts_with("ctrl_")
        || stripped.starts_with("ctrl-")
        || stripped.starts_with("vis-")
        || stripped.starts_with("weapon_")
        || stripped.starts_with("vb ")
        || stripped.starts_with("vb_")
        || stripped.starts_with("interaction")
        || stripped == "center_of_mass"
        || stripped == "com"
    {
        return true;
    }

    if stripped.ends_with("_end")
        || stripped.ends_with(".end")
        || stripped.ends_with("_nub")
        || stripped.ends_with("_tip")
        || stripped.ends_with("_leaf")
        || stripped.ends_with("_socket")
        || stripped.ends_with("_ik")
        || stripped.ends_with("top_end")
        || stripped.ends_with("headtop_end")
        || stripped.ends_with("toe_end")
        || stripped.contains("metacarpal") && !stripped.contains("thumbmetacarpal")
        || stripped.contains("palm.")
    {
        return true;
    }

    false
}

/// Return the canonical alias table for `convention`.
///
/// Alias keys are normalized lowercase strings (dot/underscore preserved for `BlenderRigify`,
/// alphanumeric-normalized for other conventions).
pub fn alias_table(convention: RigSourceConvention) -> &'static [BoneAlias] {
    match convention {
        RigSourceConvention::Canonical => CANONICAL_ALIASES,
        RigSourceConvention::Mixamo => MIXAMO_ALIASES,
        RigSourceConvention::UnrealMannequin => UNREAL_ALIASES,
        RigSourceConvention::UnityHumanoid => UNITY_ALIASES,
        RigSourceConvention::BlenderRigify => RIGIFY_ALIASES,
        RigSourceConvention::Vrm => VRM_ALIASES,
        RigSourceConvention::MayaHik => MAYA_HIK_ALIASES,
        RigSourceConvention::AetherMetaHuman => AETHER_METAHUMAN_ALIASES,
        RigSourceConvention::Unknown => &[],
    }
}

/// Detect the most likely [`RigSourceConvention`] from a skeleton's bone names.
/// Returns `(convention, confidence_0_to_1)`.
pub fn detect_source_convention(skeleton: &RigSkeleton) -> (RigSourceConvention, f32) {
    if skeleton.is_empty() {
        return (RigSourceConvention::Unknown, 0.0);
    }

    // Strong signature probes first (unique prefixes/tokens).
    let mut mixamo_prefix = 0usize;
    let mut rigify_sig = 0usize;
    let mut ue_sig = 0usize;
    let mut vrm_sig = 0usize;
    let mut hik_sig = 0usize;
    let mut unity_sig = 0usize;
    let mut canonical_sig = 0usize;
    let mut metahuman_sig = 0usize;

    for j in &skeleton.joints {
        let low = j.name.trim().to_ascii_lowercase();
        if low.contains("mixamorig") {
            mixamo_prefix += 2;
        }
        if low.starts_with("def-") || low.contains("f_index.") || low.starts_with("spine.00") {
            rigify_sig += 2;
        }
        if low == "pelvis"
            || low == "spine_01"
            || low == "clavicle_l"
            || low == "upperarm_l"
            || low == "ball_l"
            || low == "lowerarm_twist_01_l"
        {
            ue_sig += 2;
        }
        if low.starts_with("j_bip_")
            || low == "leftthumbmetacarpal"
            || low == "leftupperarm" && j.name.starts_with('l')
            || low == "upperchest" && j.name.starts_with('u')
        {
            vrm_sig += 2;
        }
        if low == "leftarmroll"
            || low == "leftforearmroll"
            || low == "leftuplegroll"
            || low == "leftlegroll"
            || low == "reference"
        {
            hik_sig += 2;
        }
        if j.name == "LeftUpperArm"
            || j.name == "LeftLowerArm"
            || j.name == "LeftThumbProximal"
            || j.name == "LeftToes"
        {
            unity_sig += 2;
        }
        if j.name == "left_upper_arm"
            || j.name == "right_upper_arm"
            || j.name == "left_lower_leg"
            || j.name == "upper_chest"
        {
            canonical_sig += 2;
        }
        if j.name == "Clavicle_L"
            || j.name == "Clavicle_R"
            || j.name == "UpperArm_L"
            || j.name == "UpperArm_R"
            || j.name == "LowerArm_L"
            || j.name == "LowerArm_R"
            || j.name == "Calf_L"
            || j.name == "Calf_R"
            || j.name == "Spine01"
            || j.name == "Spine02"
            || j.name == "Spine03"
        {
            metahuman_sig += 4;
        }
    }

    // Also score full alias table match counts for every convention.
    let mut best_conv = RigSourceConvention::Unknown;
    let mut best_score = 0.0f32;
    let mut best_hits = 0usize;

    let candidates = [
        (RigSourceConvention::Canonical, canonical_sig),
        (RigSourceConvention::Mixamo, mixamo_prefix),
        (RigSourceConvention::UnrealMannequin, ue_sig),
        (RigSourceConvention::UnityHumanoid, unity_sig),
        (RigSourceConvention::BlenderRigify, rigify_sig),
        (RigSourceConvention::Vrm, vrm_sig),
        (RigSourceConvention::MayaHik, hik_sig),
        (RigSourceConvention::AetherMetaHuman, metahuman_sig),
    ];

    for (conv, bonus) in candidates {
        let mut hits = 0usize;
        for j in &skeleton.joints {
            if is_helper_bone_name(&j.name) {
                continue;
            }
            if lookup_in_convention(&j.name, conv).is_some() {
                hits += 1;
            }
        }
        let score = hits as f32 + (bonus as f32) * 1.5;
        if score > best_score && hits >= 3 {
            best_score = score;
            best_conv = conv;
            best_hits = hits;
        }
    }

    if best_conv == RigSourceConvention::Unknown {
        return (RigSourceConvention::Unknown, 0.0);
    }

    let denom = skeleton.len().clamp(1, 20) as f32;
    let confidence = (best_hits as f32 / denom).clamp(0.0, 1.0);
    (best_conv, confidence)
}

/// Look up `raw_name` within a single [`RigSourceConvention`] table.
pub fn lookup_in_convention(
    raw_name: &str,
    convention: RigSourceConvention,
) -> Option<HumanoidBone> {
    if is_helper_bone_name(raw_name) {
        return None;
    }
    let table = alias_table(convention);
    if convention == RigSourceConvention::BlenderRigify {
        let key_def = strip_namespace_prefix(raw_name, true);
        if let Some(entry) = table.iter().find(|e| e.alias == key_def) {
            return Some(entry.bone);
        }
        let key_plain = strip_namespace_prefix(raw_name, false);
        if let Some(entry) = table.iter().find(|e| e.alias == key_plain) {
            return Some(entry.bone);
        }
        return None;
    }

    if convention == RigSourceConvention::Vrm {
        let low = raw_name.trim().to_ascii_lowercase();
        if let Some(entry) = table.iter().find(|e| e.alias == low) {
            return Some(entry.bone);
        }
    }

    let tok = normalize_bone_token(raw_name);
    table.iter().find(|e| e.alias == tok).map(|e| e.bone)
}

/// Look up `raw_name` across a preferred convention first, then all other known conventions,
/// and finally a structural fuzzy token matcher.
pub fn lookup_bone_alias(
    raw_name: &str,
    preferred: Option<RigSourceConvention>,
) -> Option<AliasMatch> {
    if is_helper_bone_name(raw_name) {
        return None;
    }

    if let Some(pref) = preferred {
        if pref != RigSourceConvention::Unknown {
            if let Some(bone) = lookup_in_convention(raw_name, pref) {
                return Some(AliasMatch {
                    bone,
                    confidence: 1.0,
                    convention: pref,
                    exact: true,
                });
            }
        }
    }

    // Check remaining conventions in priority order (skip BlenderRigify unless DEF- prefix
    // because Rigify calls hips `spine` and would collide with standard `Spine`).
    let low = raw_name.trim().to_ascii_lowercase();
    let allow_rigify =
        preferred == Some(RigSourceConvention::BlenderRigify) || low.starts_with("def-");

    for &conv in &RigSourceConvention::KNOWN {
        if Some(conv) == preferred {
            continue;
        }
        if conv == RigSourceConvention::BlenderRigify && !allow_rigify {
            continue;
        }
        if let Some(bone) = lookup_in_convention(raw_name, conv) {
            return Some(AliasMatch {
                bone,
                confidence: 0.94,
                convention: conv,
                exact: true,
            });
        }
    }

    // Fuzzy side + keyword matcher as last name-based fallback.
    fuzzy_match_bone_name(raw_name).map(|(bone, conf)| AliasMatch {
        bone,
        confidence: conf,
        convention: RigSourceConvention::Unknown,
        exact: false,
    })
}

/// Infer anatomical side (`Left`, `Right`, or `Center`) from a raw bone name.
pub fn infer_side_from_name(raw: &str) -> BoneSide {
    let low = raw.trim().to_ascii_lowercase();
    let base = low
        .rsplit_once(':')
        .map_or(low.as_str(), |(_, r)| r)
        .rsplit_once('|')
        .map_or(low.as_str(), |(_, r)| r);

    // Explicit side words
    if base.contains("left") {
        return BoneSide::Left;
    }
    if base.contains("right") {
        return BoneSide::Right;
    }

    // Delimited side tokens: .l, _l, -l, l_, .l.001, _l_01, j_bip_l_
    let tokens: Vec<&str> = base
        .split(['_', '.', '-', ' '])
        .filter(|t| !t.is_empty())
        .collect();
    for &t in &tokens {
        if t == "l" || t == "lt" || t == "lf" {
            return BoneSide::Left;
        }
        if t == "r" || t == "rt" || t == "rg" {
            return BoneSide::Right;
        }
    }

    // Trailing single letter after digit or camelCase (e.g. "ArmL", "ThighR")
    let raw_trim = raw.trim();
    if raw_trim.len() >= 3 {
        let bytes = raw_trim.as_bytes();
        let last = bytes[bytes.len() - 1];
        let prev = bytes[bytes.len() - 2];
        if (prev.is_ascii_lowercase() || prev.is_ascii_digit()) && last == b'L' {
            return BoneSide::Left;
        }
        if (prev.is_ascii_lowercase() || prev.is_ascii_digit()) && last == b'R' {
            return BoneSide::Right;
        }
    }

    BoneSide::Center
}

/// Heuristic fuzzy bone-name classifier for non-standard artist naming.
fn fuzzy_match_bone_name(raw: &str) -> Option<(HumanoidBone, f32)> {
    let side = infer_side_from_name(raw);
    let tok = normalize_bone_token(raw);
    if tok.is_empty() {
        return None;
    }
    let is_twist = tok.contains("twist") || tok.contains("roll");

    // Center torso/head
    if side == BoneSide::Center {
        if tok == "root" || tok == "reference" || tok == "origin" {
            return Some((HumanoidBone::Root, 0.78));
        }
        if tok.contains("pelvis") || tok.contains("hips") || tok == "hip" {
            return Some((HumanoidBone::Hips, 0.85));
        }
        if tok.contains("upperchest") || tok.contains("chestupper") {
            return Some((HumanoidBone::UpperChest, 0.82));
        }
        if tok.contains("chest") || tok.contains("ribcage") || tok.contains("thorax") {
            return Some((HumanoidBone::Chest, 0.80));
        }
        if tok.contains("spine") || tok.contains("abdomen") || tok.contains("waist") {
            return Some((HumanoidBone::Spine, 0.72));
        }
        if tok.contains("neck") {
            return Some((HumanoidBone::Neck, 0.80));
        }
        if tok.contains("head") || tok.contains("cranium") || tok.contains("skull") {
            return Some((HumanoidBone::Head, 0.82));
        }
        if tok.contains("jaw") {
            return Some((HumanoidBone::Jaw, 0.78));
        }
    }

    // Sided bones
    let pick = |l: HumanoidBone, r: HumanoidBone| match side {
        BoneSide::Left => Some(l),
        BoneSide::Right => Some(r),
        BoneSide::Center => None,
    };

    if tok.contains("eye") {
        return pick(HumanoidBone::LeftEye, HumanoidBone::RightEye).map(|b| (b, 0.78));
    }
    if tok.contains("clavicle") || tok.contains("collar") || tok.contains("shoulder") {
        return pick(HumanoidBone::LeftShoulder, HumanoidBone::RightShoulder).map(|b| (b, 0.80));
    }
    if tok.contains("forearm")
        || tok.contains("lowerarm")
        || tok.contains("lowarm")
        || tok.contains("elbow")
    {
        return if is_twist {
            pick(
                HumanoidBone::LeftLowerArmTwist,
                HumanoidBone::RightLowerArmTwist,
            )
            .map(|b| (b, 0.80))
        } else {
            pick(HumanoidBone::LeftLowerArm, HumanoidBone::RightLowerArm).map(|b| (b, 0.80))
        };
    }
    if tok.contains("upperarm")
        || tok.contains("uparm")
        || tok.contains("bicep")
        || tok.contains("humerus")
    {
        return if is_twist {
            pick(
                HumanoidBone::LeftUpperArmTwist,
                HumanoidBone::RightUpperArmTwist,
            )
            .map(|b| (b, 0.80))
        } else {
            pick(HumanoidBone::LeftUpperArm, HumanoidBone::RightUpperArm).map(|b| (b, 0.80))
        };
    }
    if tok.contains("thigh")
        || tok.contains("upleg")
        || tok.contains("upperleg")
        || tok.contains("femur")
    {
        return if is_twist {
            pick(
                HumanoidBone::LeftUpperLegTwist,
                HumanoidBone::RightUpperLegTwist,
            )
            .map(|b| (b, 0.80))
        } else {
            pick(HumanoidBone::LeftUpperLeg, HumanoidBone::RightUpperLeg).map(|b| (b, 0.80))
        };
    }
    if tok.contains("calf")
        || tok.contains("shin")
        || tok.contains("lowerleg")
        || tok.contains("lowleg")
        || tok.contains("knee")
        || tok.contains("tibia")
    {
        return if is_twist {
            pick(
                HumanoidBone::LeftLowerLegTwist,
                HumanoidBone::RightLowerLegTwist,
            )
            .map(|b| (b, 0.80))
        } else {
            pick(HumanoidBone::LeftLowerLeg, HumanoidBone::RightLowerLeg).map(|b| (b, 0.80))
        };
    }
    if tok.contains("toe") || tok.contains("ball") {
        return pick(HumanoidBone::LeftToes, HumanoidBone::RightToes).map(|b| (b, 0.78));
    }
    if tok.contains("foot") || tok.contains("ankle") {
        return pick(HumanoidBone::LeftFoot, HumanoidBone::RightFoot).map(|b| (b, 0.80));
    }

    // Fingers before generic hand so "LeftHandIndex1" doesn't match Hand.
    if let Some((finger_bone, conf)) = fuzzy_finger(&tok, side) {
        return Some((finger_bone, conf));
    }

    if tok.contains("hand") || tok.contains("wrist") {
        return pick(HumanoidBone::LeftHand, HumanoidBone::RightHand).map(|b| (b, 0.80));
    }

    None
}

fn fuzzy_finger(tok: &str, side: BoneSide) -> Option<(HumanoidBone, f32)> {
    let is_left = match side {
        BoneSide::Left => true,
        BoneSide::Right => false,
        BoneSide::Center => return None,
    };

    let seg = if tok.contains("distal") || tok.contains("03") || tok.ends_with('3') {
        2
    } else if tok.contains("intermediate")
        || tok.contains("medial")
        || tok.contains("02")
        || tok.ends_with('2')
    {
        1
    } else if tok.contains("proximal") || tok.contains("01") || tok.ends_with('1') {
        0
    } else {
        return None;
    };

    let bone = if tok.contains("thumb") {
        match (is_left, seg) {
            (true, 0) => HumanoidBone::LeftThumbProximal,
            (true, 1) => HumanoidBone::LeftThumbIntermediate,
            (true, 2) => HumanoidBone::LeftThumbDistal,
            (false, 0) => HumanoidBone::RightThumbProximal,
            (false, 1) => HumanoidBone::RightThumbIntermediate,
            _ => HumanoidBone::RightThumbDistal,
        }
    } else if tok.contains("index") {
        match (is_left, seg) {
            (true, 0) => HumanoidBone::LeftIndexProximal,
            (true, 1) => HumanoidBone::LeftIndexIntermediate,
            (true, 2) => HumanoidBone::LeftIndexDistal,
            (false, 0) => HumanoidBone::RightIndexProximal,
            (false, 1) => HumanoidBone::RightIndexIntermediate,
            _ => HumanoidBone::RightIndexDistal,
        }
    } else if tok.contains("middle") {
        match (is_left, seg) {
            (true, 0) => HumanoidBone::LeftMiddleProximal,
            (true, 1) => HumanoidBone::LeftMiddleIntermediate,
            (true, 2) => HumanoidBone::LeftMiddleDistal,
            (false, 0) => HumanoidBone::RightMiddleProximal,
            (false, 1) => HumanoidBone::RightMiddleIntermediate,
            _ => HumanoidBone::RightMiddleDistal,
        }
    } else if tok.contains("ring") {
        match (is_left, seg) {
            (true, 0) => HumanoidBone::LeftRingProximal,
            (true, 1) => HumanoidBone::LeftRingIntermediate,
            (true, 2) => HumanoidBone::LeftRingDistal,
            (false, 0) => HumanoidBone::RightRingProximal,
            (false, 1) => HumanoidBone::RightRingIntermediate,
            _ => HumanoidBone::RightRingDistal,
        }
    } else if tok.contains("pinky") || tok.contains("little") {
        match (is_left, seg) {
            (true, 0) => HumanoidBone::LeftLittleProximal,
            (true, 1) => HumanoidBone::LeftLittleIntermediate,
            (true, 2) => HumanoidBone::LeftLittleDistal,
            (false, 0) => HumanoidBone::RightLittleProximal,
            (false, 1) => HumanoidBone::RightLittleIntermediate,
            _ => HumanoidBone::RightLittleDistal,
        }
    } else {
        return None;
    };

    Some((bone, 0.78))
}

macro_rules! aliases {
    ($name:ident; $(($alias:literal, $bone:ident),)+) => {
        static $name: &[BoneAlias] = &[
            $(BoneAlias { alias: $alias, bone: HumanoidBone::$bone },)+
        ];
    };
}

// 1. Aether Canonical (normalized alphanumeric forms of HumanoidBone::canonical_name)
aliases! {
    CANONICAL_ALIASES;
    ("root", Root),
    ("hips", Hips),
    ("spine", Spine),
    ("chest", Chest),
    ("upperchest", UpperChest),
    ("neck", Neck),
    ("upperneck", UpperNeck),
    ("head", Head),
    ("jaw", Jaw),
    ("lefteye", LeftEye),
    ("righteye", RightEye),
    ("leftshoulder", LeftShoulder),
    ("leftupperarm", LeftUpperArm),
    ("leftupperarmtwist", LeftUpperArmTwist),
    ("leftlowerarm", LeftLowerArm),
    ("leftlowerarmtwist", LeftLowerArmTwist),
    ("lefthand", LeftHand),
    ("rightshoulder", RightShoulder),
    ("rightupperarm", RightUpperArm),
    ("rightupperarmtwist", RightUpperArmTwist),
    ("rightlowerarm", RightLowerArm),
    ("rightlowerarmtwist", RightLowerArmTwist),
    ("righthand", RightHand),
    ("leftupperleg", LeftUpperLeg),
    ("leftupperlegtwist", LeftUpperLegTwist),
    ("leftlowerleg", LeftLowerLeg),
    ("leftlowerlegtwist", LeftLowerLegTwist),
    ("leftfoot", LeftFoot),
    ("lefttoes", LeftToes),
    ("rightupperleg", RightUpperLeg),
    ("rightupperlegtwist", RightUpperLegTwist),
    ("rightlowerleg", RightLowerLeg),
    ("rightlowerlegtwist", RightLowerLegTwist),
    ("rightfoot", RightFoot),
    ("righttoes", RightToes),
    ("leftthumbproximal", LeftThumbProximal),
    ("leftthumbintermediate", LeftThumbIntermediate),
    ("leftthumbdistal", LeftThumbDistal),
    ("leftindexproximal", LeftIndexProximal),
    ("leftindexintermediate", LeftIndexIntermediate),
    ("leftindexdistal", LeftIndexDistal),
    ("leftmiddleproximal", LeftMiddleProximal),
    ("leftmiddleintermediate", LeftMiddleIntermediate),
    ("leftmiddledistal", LeftMiddleDistal),
    ("leftringproximal", LeftRingProximal),
    ("leftringintermediate", LeftRingIntermediate),
    ("leftringdistal", LeftRingDistal),
    ("leftlittleproximal", LeftLittleProximal),
    ("leftlittleintermediate", LeftLittleIntermediate),
    ("leftlittledistal", LeftLittleDistal),
    ("rightthumbproximal", RightThumbProximal),
    ("rightthumbintermediate", RightThumbIntermediate),
    ("rightthumbdistal", RightThumbDistal),
    ("rightindexproximal", RightIndexProximal),
    ("rightindexintermediate", RightIndexIntermediate),
    ("rightindexdistal", RightIndexDistal),
    ("rightmiddleproximal", RightMiddleProximal),
    ("rightmiddleintermediate", RightMiddleIntermediate),
    ("rightmiddledistal", RightMiddleDistal),
    ("rightringproximal", RightRingProximal),
    ("rightringintermediate", RightRingIntermediate),
    ("rightringdistal", RightRingDistal),
    ("rightlittleproximal", RightLittleProximal),
    ("rightlittleintermediate", RightLittleIntermediate),
    ("rightlittledistal", RightLittleDistal),
}

// 2. Mixamo (52/65-bone standard after stripping `mixamorig:` / `mixamorig_`)
aliases! {
    MIXAMO_ALIASES;
    ("hips", Hips),
    ("spine", Spine),
    ("spine1", Chest),
    ("spine2", UpperChest),
    ("neck", Neck),
    ("head", Head),
    ("leftshoulder", LeftShoulder),
    ("leftarm", LeftUpperArm),
    ("leftforearm", LeftLowerArm),
    ("lefthand", LeftHand),
    ("rightshoulder", RightShoulder),
    ("rightarm", RightUpperArm),
    ("rightforearm", RightLowerArm),
    ("righthand", RightHand),
    ("leftupleg", LeftUpperLeg),
    ("leftleg", LeftLowerLeg),
    ("leftfoot", LeftFoot),
    ("lefttoebase", LeftToes),
    ("rightupleg", RightUpperLeg),
    ("rightleg", RightLowerLeg),
    ("rightfoot", RightFoot),
    ("righttoebase", RightToes),
    ("lefthandthumb1", LeftThumbProximal),
    ("lefthandthumb2", LeftThumbIntermediate),
    ("lefthandthumb3", LeftThumbDistal),
    ("lefthandindex1", LeftIndexProximal),
    ("lefthandindex2", LeftIndexIntermediate),
    ("lefthandindex3", LeftIndexDistal),
    ("lefthandmiddle1", LeftMiddleProximal),
    ("lefthandmiddle2", LeftMiddleIntermediate),
    ("lefthandmiddle3", LeftMiddleDistal),
    ("lefthandring1", LeftRingProximal),
    ("lefthandring2", LeftRingIntermediate),
    ("lefthandring3", LeftRingDistal),
    ("lefthandpinky1", LeftLittleProximal),
    ("lefthandpinky2", LeftLittleIntermediate),
    ("lefthandpinky3", LeftLittleDistal),
    ("righthandthumb1", RightThumbProximal),
    ("righthandthumb2", RightThumbIntermediate),
    ("righthandthumb3", RightThumbDistal),
    ("righthandindex1", RightIndexProximal),
    ("righthandindex2", RightIndexIntermediate),
    ("righthandindex3", RightIndexDistal),
    ("righthandmiddle1", RightMiddleProximal),
    ("righthandmiddle2", RightMiddleIntermediate),
    ("righthandmiddle3", RightMiddleDistal),
    ("righthandring1", RightRingProximal),
    ("righthandring2", RightRingIntermediate),
    ("righthandring3", RightRingDistal),
    ("righthandpinky1", RightLittleProximal),
    ("righthandpinky2", RightLittleIntermediate),
    ("righthandpinky3", RightLittleDistal),
}

// 3. Unreal Engine 4 & 5 Mannequin (SK_Mannequin / Manny / Quinn)
aliases! {
    UNREAL_ALIASES;
    ("root", Root),
    ("pelvis", Hips),
    ("spine01", Spine),
    ("spine02", Chest),
    ("spine03", UpperChest),
    ("neck01", Neck),
    ("neck02", UpperNeck),
    ("head", Head),
    ("claviclel", LeftShoulder),
    ("upperarml", LeftUpperArm),
    ("upperarmtwist01l", LeftUpperArmTwist),
    ("lowerarml", LeftLowerArm),
    ("lowerarmtwist01l", LeftLowerArmTwist),
    ("handl", LeftHand),
    ("clavicler", RightShoulder),
    ("upperarmr", RightUpperArm),
    ("upperarmtwist01r", RightUpperArmTwist),
    ("lowerarmr", RightLowerArm),
    ("lowerarmtwist01r", RightLowerArmTwist),
    ("handr", RightHand),
    ("thighl", LeftUpperLeg),
    ("thightwist01l", LeftUpperLegTwist),
    ("calfl", LeftLowerLeg),
    ("calftwist01l", LeftLowerLegTwist),
    ("footl", LeftFoot),
    ("balll", LeftToes),
    ("thighr", RightUpperLeg),
    ("thightwist01r", RightUpperLegTwist),
    ("calfr", RightLowerLeg),
    ("calftwist01r", RightLowerLegTwist),
    ("footr", RightFoot),
    ("ballr", RightToes),
    ("thumb01l", LeftThumbProximal),
    ("thumb02l", LeftThumbIntermediate),
    ("thumb03l", LeftThumbDistal),
    ("index01l", LeftIndexProximal),
    ("index02l", LeftIndexIntermediate),
    ("index03l", LeftIndexDistal),
    ("middle01l", LeftMiddleProximal),
    ("middle02l", LeftMiddleIntermediate),
    ("middle03l", LeftMiddleDistal),
    ("ring01l", LeftRingProximal),
    ("ring02l", LeftRingIntermediate),
    ("ring03l", LeftRingDistal),
    ("pinky01l", LeftLittleProximal),
    ("pinky02l", LeftLittleIntermediate),
    ("pinky03l", LeftLittleDistal),
    ("thumb01r", RightThumbProximal),
    ("thumb02r", RightThumbIntermediate),
    ("thumb03r", RightThumbDistal),
    ("index01r", RightIndexProximal),
    ("index02r", RightIndexIntermediate),
    ("index03r", RightIndexDistal),
    ("middle01r", RightMiddleProximal),
    ("middle02r", RightMiddleIntermediate),
    ("middle03r", RightMiddleDistal),
    ("ring01r", RightRingProximal),
    ("ring02r", RightRingIntermediate),
    ("ring03r", RightRingDistal),
    ("pinky01r", RightLittleProximal),
    ("pinky02r", RightLittleIntermediate),
    ("pinky03r", RightLittleDistal),
}

// 4. Unity Humanoid / Mecanim Avatar
aliases! {
    UNITY_ALIASES;
    ("root", Root),
    ("hips", Hips),
    ("spine", Spine),
    ("chest", Chest),
    ("upperchest", UpperChest),
    ("neck", Neck),
    ("head", Head),
    ("jaw", Jaw),
    ("lefteye", LeftEye),
    ("righteye", RightEye),
    ("leftshoulder", LeftShoulder),
    ("leftupperarm", LeftUpperArm),
    ("leftlowerarm", LeftLowerArm),
    ("lefthand", LeftHand),
    ("rightshoulder", RightShoulder),
    ("rightupperarm", RightUpperArm),
    ("rightlowerarm", RightLowerArm),
    ("righthand", RightHand),
    ("leftupperleg", LeftUpperLeg),
    ("leftlowerleg", LeftLowerLeg),
    ("leftfoot", LeftFoot),
    ("lefttoes", LeftToes),
    ("rightupperleg", RightUpperLeg),
    ("rightlowerleg", RightLowerLeg),
    ("rightfoot", RightFoot),
    ("righttoes", RightToes),
    ("leftthumbproximal", LeftThumbProximal),
    ("leftthumbintermediate", LeftThumbIntermediate),
    ("leftthumbdistal", LeftThumbDistal),
    ("leftindexproximal", LeftIndexProximal),
    ("leftindexintermediate", LeftIndexIntermediate),
    ("leftindexdistal", LeftIndexDistal),
    ("leftmiddleproximal", LeftMiddleProximal),
    ("leftmiddleintermediate", LeftMiddleIntermediate),
    ("leftmiddledistal", LeftMiddleDistal),
    ("leftringproximal", LeftRingProximal),
    ("leftringintermediate", LeftRingIntermediate),
    ("leftringdistal", LeftRingDistal),
    ("leftlittleproximal", LeftLittleProximal),
    ("leftlittleintermediate", LeftLittleIntermediate),
    ("leftlittledistal", LeftLittleDistal),
    ("rightthumbproximal", RightThumbProximal),
    ("rightthumbintermediate", RightThumbIntermediate),
    ("rightthumbdistal", RightThumbDistal),
    ("rightindexproximal", RightIndexProximal),
    ("rightindexintermediate", RightIndexIntermediate),
    ("rightindexdistal", RightIndexDistal),
    ("rightmiddleproximal", RightMiddleProximal),
    ("rightmiddleintermediate", RightMiddleIntermediate),
    ("rightmiddledistal", RightMiddleDistal),
    ("rightringproximal", RightRingProximal),
    ("rightringintermediate", RightRingIntermediate),
    ("rightringdistal", RightRingDistal),
    ("rightlittleproximal", RightLittleProximal),
    ("rightlittleintermediate", RightLittleIntermediate),
    ("rightlittledistal", RightLittleDistal),
}

// 5. Blender Rigify (DEF-* deformation skeleton and human metarig)
aliases! {
    RIGIFY_ALIASES;
    ("root", Root),
    ("def-spine", Hips),
    ("def-spine.001", Spine),
    ("def-spine.002", Chest),
    ("def-spine.003", UpperChest),
    ("def-spine.004", Neck),
    ("def-spine.005", UpperNeck),
    ("def-spine.006", Head),
    ("def-pelvis", Hips),
    ("def-hips", Hips),
    ("def-chest", Chest),
    ("def-neck", Neck),
    ("def-head", Head),
    ("def-jaw", Jaw),
    ("def-eye.l", LeftEye),
    ("def-eye.r", RightEye),
    ("def-shoulder.l", LeftShoulder),
    ("def-clavicle.l", LeftShoulder),
    ("def-upper_arm.l", LeftUpperArm),
    ("def-upper_arm.l.001", LeftUpperArmTwist),
    ("def-forearm.l", LeftLowerArm),
    ("def-lower_arm.l", LeftLowerArm),
    ("def-forearm.l.001", LeftLowerArmTwist),
    ("def-hand.l", LeftHand),
    ("def-shoulder.r", RightShoulder),
    ("def-clavicle.r", RightShoulder),
    ("def-upper_arm.r", RightUpperArm),
    ("def-upper_arm.r.001", RightUpperArmTwist),
    ("def-forearm.r", RightLowerArm),
    ("def-lower_arm.r", RightLowerArm),
    ("def-forearm.r.001", RightLowerArmTwist),
    ("def-hand.r", RightHand),
    ("def-thigh.l", LeftUpperLeg),
    ("def-thigh.l.001", LeftUpperLegTwist),
    ("def-shin.l", LeftLowerLeg),
    ("def-shin.l.001", LeftLowerLegTwist),
    ("def-foot.l", LeftFoot),
    ("def-toe.l", LeftToes),
    ("def-thigh.r", RightUpperLeg),
    ("def-thigh.r.001", RightUpperLegTwist),
    ("def-shin.r", RightLowerLeg),
    ("def-shin.r.001", RightLowerLegTwist),
    ("def-foot.r", RightFoot),
    ("def-toe.r", RightToes),
    ("def-thumb.01.l", LeftThumbProximal),
    ("def-thumb.02.l", LeftThumbIntermediate),
    ("def-thumb.03.l", LeftThumbDistal),
    ("def-f_index.01.l", LeftIndexProximal),
    ("def-f_index.02.l", LeftIndexIntermediate),
    ("def-f_index.03.l", LeftIndexDistal),
    ("def-f_middle.01.l", LeftMiddleProximal),
    ("def-f_middle.02.l", LeftMiddleIntermediate),
    ("def-f_middle.03.l", LeftMiddleDistal),
    ("def-f_ring.01.l", LeftRingProximal),
    ("def-f_ring.02.l", LeftRingIntermediate),
    ("def-f_ring.03.l", LeftRingDistal),
    ("def-f_pinky.01.l", LeftLittleProximal),
    ("def-f_pinky.02.l", LeftLittleIntermediate),
    ("def-f_pinky.03.l", LeftLittleDistal),
    ("def-thumb.01.r", RightThumbProximal),
    ("def-thumb.02.r", RightThumbIntermediate),
    ("def-thumb.03.r", RightThumbDistal),
    ("def-f_index.01.r", RightIndexProximal),
    ("def-f_index.02.r", RightIndexIntermediate),
    ("def-f_index.03.r", RightIndexDistal),
    ("def-f_middle.01.r", RightMiddleProximal),
    ("def-f_middle.02.r", RightMiddleIntermediate),
    ("def-f_middle.03.r", RightMiddleDistal),
    ("def-f_ring.01.r", RightRingProximal),
    ("def-f_ring.02.r", RightRingIntermediate),
    ("def-f_ring.03.r", RightRingDistal),
    ("def-f_pinky.01.r", RightLittleProximal),
    ("def-f_pinky.02.r", RightLittleIntermediate),
    ("def-f_pinky.03.r", RightLittleDistal),
    // Metarig names without DEF- prefix
    ("spine", Hips),
    ("spine.001", Spine),
    ("spine.002", Chest),
    ("spine.003", UpperChest),
    ("spine.004", Neck),
    ("spine.005", UpperNeck),
    ("spine.006", Head),
    ("shoulder.l", LeftShoulder),
    ("upper_arm.l", LeftUpperArm),
    ("forearm.l", LeftLowerArm),
    ("hand.l", LeftHand),
    ("shoulder.r", RightShoulder),
    ("upper_arm.r", RightUpperArm),
    ("forearm.r", RightLowerArm),
    ("hand.r", RightHand),
    ("thigh.l", LeftUpperLeg),
    ("shin.l", LeftLowerLeg),
    ("foot.l", LeftFoot),
    ("toe.l", LeftToes),
    ("thigh.r", RightUpperLeg),
    ("shin.r", RightLowerLeg),
    ("foot.r", RightFoot),
    ("toe.r", RightToes),
    ("thumb.01.l", LeftThumbProximal),
    ("thumb.02.l", LeftThumbIntermediate),
    ("thumb.03.l", LeftThumbDistal),
    ("f_index.01.l", LeftIndexProximal),
    ("f_index.02.l", LeftIndexIntermediate),
    ("f_index.03.l", LeftIndexDistal),
    ("f_middle.01.l", LeftMiddleProximal),
    ("f_middle.02.l", LeftMiddleIntermediate),
    ("f_middle.03.l", LeftMiddleDistal),
    ("f_ring.01.l", LeftRingProximal),
    ("f_ring.02.l", LeftRingIntermediate),
    ("f_ring.03.l", LeftRingDistal),
    ("f_pinky.01.l", LeftLittleProximal),
    ("f_pinky.02.l", LeftLittleIntermediate),
    ("f_pinky.03.l", LeftLittleDistal),
    ("thumb.01.r", RightThumbProximal),
    ("thumb.02.r", RightThumbIntermediate),
    ("thumb.03.r", RightThumbDistal),
    ("f_index.01.r", RightIndexProximal),
    ("f_index.02.r", RightIndexIntermediate),
    ("f_index.03.r", RightIndexDistal),
    ("f_middle.01.r", RightMiddleProximal),
    ("f_middle.02.r", RightMiddleIntermediate),
    ("f_middle.03.r", RightMiddleDistal),
    ("f_ring.01.r", RightRingProximal),
    ("f_ring.02.r", RightRingIntermediate),
    ("f_ring.03.r", RightRingDistal),
    ("f_pinky.01.r", RightLittleProximal),
    ("f_pinky.02.r", RightLittleIntermediate),
    ("f_pinky.03.r", RightLittleDistal),
}

// 6. VRM 1.0 (`VRMC_vrm-1.0`) + VRM 0.x / VRoid (`J_Bip_*`)
aliases! {
    VRM_ALIASES;
    ("hips", Hips),
    ("spine", Spine),
    ("chest", Chest),
    ("upperchest", UpperChest),
    ("neck", Neck),
    ("head", Head),
    ("jaw", Jaw),
    ("lefteye", LeftEye),
    ("righteye", RightEye),
    ("leftshoulder", LeftShoulder),
    ("leftupperarm", LeftUpperArm),
    ("leftlowerarm", LeftLowerArm),
    ("lefthand", LeftHand),
    ("rightshoulder", RightShoulder),
    ("rightupperarm", RightUpperArm),
    ("rightlowerarm", RightLowerArm),
    ("righthand", RightHand),
    ("leftupperleg", LeftUpperLeg),
    ("leftlowerleg", LeftLowerLeg),
    ("leftfoot", LeftFoot),
    ("lefttoes", LeftToes),
    ("rightupperleg", RightUpperLeg),
    ("rightlowerleg", RightLowerLeg),
    ("rightfoot", RightFoot),
    ("righttoes", RightToes),
    // VRM 1.0 uses metacarpal/proximal/distal for thumb
    ("leftthumbmetacarpal", LeftThumbProximal),
    ("leftthumbproximal", LeftThumbIntermediate),
    ("leftthumbdistal", LeftThumbDistal),
    ("leftindexproximal", LeftIndexProximal),
    ("leftindexintermediate", LeftIndexIntermediate),
    ("leftindexdistal", LeftIndexDistal),
    ("leftmiddleproximal", LeftMiddleProximal),
    ("leftmiddleintermediate", LeftMiddleIntermediate),
    ("leftmiddledistal", LeftMiddleDistal),
    ("leftringproximal", LeftRingProximal),
    ("leftringintermediate", LeftRingIntermediate),
    ("leftringdistal", LeftRingDistal),
    ("leftlittleproximal", LeftLittleProximal),
    ("leftlittleintermediate", LeftLittleIntermediate),
    ("leftlittledistal", LeftLittleDistal),
    ("rightthumbmetacarpal", RightThumbProximal),
    ("rightthumbproximal", RightThumbIntermediate),
    ("rightthumbdistal", RightThumbDistal),
    ("rightindexproximal", RightIndexProximal),
    ("rightindexintermediate", RightIndexIntermediate),
    ("rightindexdistal", RightIndexDistal),
    ("rightmiddleproximal", RightMiddleProximal),
    ("rightmiddleintermediate", RightMiddleIntermediate),
    ("rightmiddledistal", RightMiddleDistal),
    ("rightringproximal", RightRingProximal),
    ("rightringintermediate", RightRingIntermediate),
    ("rightringdistal", RightRingDistal),
    ("rightlittleproximal", RightLittleProximal),
    ("rightlittleintermediate", RightLittleIntermediate),
    ("rightlittledistal", RightLittleDistal),
    // VRoid / VRM 0.x J_Bip naming
    ("j_bip_c_hips", Hips),
    ("j_bip_c_spine", Spine),
    ("j_bip_c_chest", Chest),
    ("j_bip_c_upperchest", UpperChest),
    ("j_bip_c_neck", Neck),
    ("j_bip_c_head", Head),
    ("j_bip_l_shoulder", LeftShoulder),
    ("j_bip_l_upperarm", LeftUpperArm),
    ("j_bip_l_lowerarm", LeftLowerArm),
    ("j_bip_l_hand", LeftHand),
    ("j_bip_r_shoulder", RightShoulder),
    ("j_bip_r_upperarm", RightUpperArm),
    ("j_bip_r_lowerarm", RightLowerArm),
    ("j_bip_r_hand", RightHand),
    ("j_bip_l_upperleg", LeftUpperLeg),
    ("j_bip_l_lowerleg", LeftLowerLeg),
    ("j_bip_l_foot", LeftFoot),
    ("j_bip_l_toebase", LeftToes),
    ("j_bip_r_upperleg", RightUpperLeg),
    ("j_bip_r_lowerleg", RightLowerLeg),
    ("j_bip_r_foot", RightFoot),
    ("j_bip_r_toebase", RightToes),
    ("j_bip_l_thumb1", LeftThumbProximal),
    ("j_bip_l_thumb2", LeftThumbIntermediate),
    ("j_bip_l_thumb3", LeftThumbDistal),
    ("j_bip_l_index1", LeftIndexProximal),
    ("j_bip_l_index2", LeftIndexIntermediate),
    ("j_bip_l_index3", LeftIndexDistal),
    ("j_bip_l_middle1", LeftMiddleProximal),
    ("j_bip_l_middle2", LeftMiddleIntermediate),
    ("j_bip_l_middle3", LeftMiddleDistal),
    ("j_bip_l_ring1", LeftRingProximal),
    ("j_bip_l_ring2", LeftRingIntermediate),
    ("j_bip_l_ring3", LeftRingDistal),
    ("j_bip_l_little1", LeftLittleProximal),
    ("j_bip_l_little2", LeftLittleIntermediate),
    ("j_bip_l_little3", LeftLittleDistal),
    ("j_bip_r_thumb1", RightThumbProximal),
    ("j_bip_r_thumb2", RightThumbIntermediate),
    ("j_bip_r_thumb3", RightThumbDistal),
    ("j_bip_r_index1", RightIndexProximal),
    ("j_bip_r_index2", RightIndexIntermediate),
    ("j_bip_r_index3", RightIndexDistal),
    ("j_bip_r_middle1", RightMiddleProximal),
    ("j_bip_r_middle2", RightMiddleIntermediate),
    ("j_bip_r_middle3", RightMiddleDistal),
    ("j_bip_r_ring1", RightRingProximal),
    ("j_bip_r_ring2", RightRingIntermediate),
    ("j_bip_r_ring3", RightRingDistal),
    ("j_bip_r_little1", RightLittleProximal),
    ("j_bip_r_little2", RightLittleIntermediate),
    ("j_bip_r_little3", RightLittleDistal),
}

// 7. Maya HumanIK (HIK)
aliases! {
    MAYA_HIK_ALIASES;
    ("reference", Root),
    ("hips", Hips),
    ("spine", Spine),
    ("spine1", Chest),
    ("spine2", UpperChest),
    ("neck", Neck),
    ("neck1", UpperNeck),
    ("head", Head),
    ("jaw", Jaw),
    ("lefteye", LeftEye),
    ("righteye", RightEye),
    ("leftshoulder", LeftShoulder),
    ("leftarm", LeftUpperArm),
    ("leftarmroll", LeftUpperArmTwist),
    ("leftforearm", LeftLowerArm),
    ("leftforearmroll", LeftLowerArmTwist),
    ("lefthand", LeftHand),
    ("rightshoulder", RightShoulder),
    ("rightarm", RightUpperArm),
    ("rightarmroll", RightUpperArmTwist),
    ("rightforearm", RightLowerArm),
    ("rightforearmroll", RightLowerArmTwist),
    ("righthand", RightHand),
    ("leftupleg", LeftUpperLeg),
    ("leftuplegroll", LeftUpperLegTwist),
    ("leftleg", LeftLowerLeg),
    ("leftlegroll", LeftLowerLegTwist),
    ("leftfoot", LeftFoot),
    ("lefttoebase", LeftToes),
    ("rightupleg", RightUpperLeg),
    ("rightuplegroll", RightUpperLegTwist),
    ("rightleg", RightLowerLeg),
    ("rightlegroll", RightLowerLegTwist),
    ("rightfoot", RightFoot),
    ("righttoebase", RightToes),
    ("lefthandthumb1", LeftThumbProximal),
    ("lefthandthumb2", LeftThumbIntermediate),
    ("lefthandthumb3", LeftThumbDistal),
    ("lefthandindex1", LeftIndexProximal),
    ("lefthandindex2", LeftIndexIntermediate),
    ("lefthandindex3", LeftIndexDistal),
    ("lefthandmiddle1", LeftMiddleProximal),
    ("lefthandmiddle2", LeftMiddleIntermediate),
    ("lefthandmiddle3", LeftMiddleDistal),
    ("lefthandring1", LeftRingProximal),
    ("lefthandring2", LeftRingIntermediate),
    ("lefthandring3", LeftRingDistal),
    ("lefthandpinky1", LeftLittleProximal),
    ("lefthandpinky2", LeftLittleIntermediate),
    ("lefthandpinky3", LeftLittleDistal),
    ("righthandthumb1", RightThumbProximal),
    ("righthandthumb2", RightThumbIntermediate),
    ("righthandthumb3", RightThumbDistal),
    ("righthandindex1", RightIndexProximal),
    ("righthandindex2", RightIndexIntermediate),
    ("righthandindex3", RightIndexDistal),
    ("righthandmiddle1", RightMiddleProximal),
    ("righthandmiddle2", RightMiddleIntermediate),
    ("righthandmiddle3", RightMiddleDistal),
    ("righthandring1", RightRingProximal),
    ("righthandring2", RightRingIntermediate),
    ("righthandring3", RightRingDistal),
    ("righthandpinky1", RightLittleProximal),
    ("righthandpinky2", RightLittleIntermediate),
    ("righthandpinky3", RightLittleDistal),
}

// 8. Aether MetaHuman (`aether_core::metahuman`)
aliases! {
    AETHER_METAHUMAN_ALIASES;
    ("pelvis", Hips),
    ("spine01", Spine),
    ("spine02", Chest),
    ("spine03", UpperChest),
    ("neck", Neck),
    ("head", Head),
    ("jaw", Jaw),
    ("claviclel", LeftShoulder),
    ("upperarml", LeftUpperArm),
    ("lowerarml", LeftLowerArm),
    ("handl", LeftHand),
    ("clavicler", RightShoulder),
    ("upperarmr", RightUpperArm),
    ("lowerarmr", RightLowerArm),
    ("handr", RightHand),
    ("thighl", LeftUpperLeg),
    ("calfl", LeftLowerLeg),
    ("footl", LeftFoot),
    ("toel", LeftToes),
    ("thighr", RightUpperLeg),
    ("calfr", RightLowerLeg),
    ("footr", RightFoot),
    ("toer", RightToes),
}
