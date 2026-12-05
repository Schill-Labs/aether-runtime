//! Bone count, humanoid map coverage, zero-weight vertices.

use aether_core::{canonical_mixamo_role, normalize_mixamo_bone_name};
use aether_diag::codes;
use aether_diag::Diagnostic;
use serde_json::json;

use super::mesh::{round6, GameAsset};

/// Body roles [`canonical_mixamo_role`] returns for a full humanoid. Fingers are not required.
const BODY: [&str; 21] = [
    "hips",
    "spine",
    "chest",
    "neck",
    "head",
    "left_shoulder",
    "left_upper_arm",
    "left_forearm",
    "left_hand",
    "right_shoulder",
    "right_upper_arm",
    "right_forearm",
    "right_hand",
    "left_thigh",
    "left_shin",
    "left_foot",
    "left_toe",
    "right_thigh",
    "right_shin",
    "right_foot",
    "right_toe",
];

/// Above this, [`codes::GEN_BONES`] fires. The body map is 21 roles; a full Mixamo rig is 65.
const BONE_MAX: usize = 256;

/// Coverage of [`BODY`], or `None` when the asset has no bones.
pub fn humanoid_coverage(bones: &[String]) -> Option<f64> {
    if bones.is_empty() {
        return None;
    }
    let mut hit = [false; BODY.len()];
    for name in bones {
        let norm = normalize_mixamo_bone_name(name);
        let Some((role, finger)) = canonical_mixamo_role(&norm) else {
            continue;
        };
        if finger {
            continue;
        }
        if let Some(i) = BODY.iter().position(|item| *item == role) {
            hit[i] = true;
        }
    }
    Some(hit.iter().filter(|on| **on).count() as f64 / BODY.len() as f64)
}

/// Rig findings. Props with no bones are silent.
pub fn rig_check(asset: &GameAsset, class: &str) -> (Vec<Diagnostic>, Option<f64>) {
    let coverage = humanoid_coverage(&asset.bones);
    if asset.bones.is_empty() && class != "character" {
        return (Vec::new(), None);
    }
    let mut out = Vec::new();
    if asset.bones.is_empty() || asset.bones.len() > BONE_MAX {
        out.push(
            Diagnostic::new(
                &codes::GEN_BONES,
                format!("{} bones; budget is 1..={BONE_MAX}", asset.bones.len()),
            )
            .with_asset(&asset.name)
            .with_span("bones")
            .with_fix_args(json!({ "bones": asset.bones.len(), "max": BONE_MAX })),
        );
    }
    if let Some(coverage) = coverage {
        if coverage < 0.95 {
            out.push(
                Diagnostic::new(
                    &codes::GEN_HUMANOID,
                    format!("humanoid coverage {}", round6(coverage)),
                )
                .with_asset(&asset.name)
                .with_span("bones")
                .with_fix_args(json!({ "coverage": round6(coverage) })),
            );
        }
    }
    if asset.weights.len() == asset.positions.len() && !asset.positions.is_empty() {
        let zero = asset
            .weights
            .iter()
            .filter(|w| w.iter().sum::<f32>() <= 1e-6)
            .count();
        if zero > 0 {
            out.push(
                Diagnostic::new(
                    &codes::GEN_ZERO_WEIGHT,
                    format!("{zero} vertices have zero skin weights"),
                )
                .with_asset(&asset.name)
                .with_span("weights")
                .with_fix_args(json!({ "vertices": zero })),
            );
        }
    }
    (out, coverage)
}
