//! Modular digital-human rig pipeline on open formats (`anim.digital_human`,
//! `anim.facial_animation`).
//!
//! What this is: a validator and re-proportioner for glTF/GLB characters that follow the
//! common humanoid bone roles and carry ARKit-named morph targets (the format every major
//! character tool can export). [`analyze`] reports exactly which body roles and which of the 52
//! facial channels a character has, so a pipeline knows whether it can drive body animation and
//! facial animation from it. [`reproportion`] changes height, leg, arm and shoulder proportions
//! of a skeleton and re-poses the skinned mesh and morph deltas to match.
//!
//! What this is not: a MetaHuman-class authoring tool. It makes no faces, hair or skin shaders.
//! The character mesh itself comes from the artist's DCC export.

use crate::anim_gltf::{GltfCharacter, GltfMorphDelta};
use crate::animation::{JointPose, Skeleton};
use crate::mixamo::{canonical_mixamo_role, normalize_mixamo_bone_name};
use glam::{Mat4, Vec3};

/// Roles every humanoid animation clip and the retargeter rely on.
pub const CORE_ROLES: [&str; 15] = [
    "hips", "spine", "chest", "neck", "head", "left_thigh", "left_shin", "left_foot", "right_thigh", "right_shin", "right_foot", "left_upper_arm", "left_forearm", "left_hand", "right_upper_arm",
];
const CORE_ROLES_EXTRA: [&str; 2] = ["right_forearm", "right_hand"];

#[derive(Clone, Debug, PartialEq)]
pub struct DigitalHumanReport {
    pub roles_found: Vec<String>,
    pub roles_missing: Vec<String>,
    pub finger_bones: usize,
    pub arkit_mapped: usize,
    pub arkit_missing: Vec<&'static str>,
    pub extra_morph_targets: usize,
    pub has_skinned_mesh: bool,
    pub vertex_count: usize,
    /// All core body roles present: body clips and the retargeter will work.
    pub body_ready: bool,
    /// At least 40 of the 52 ARKit channels present: facial and lip-sync curves will drive it.
    pub face_ready: bool,
}

pub fn analyze(ch: &GltfCharacter) -> DigitalHumanReport {
    let mut found = Vec::new();
    let mut fingers = 0;
    for j in &ch.skeleton.joints {
        if let Some((role, finger)) = canonical_mixamo_role(&normalize_mixamo_bone_name(&j.name)) {
            if finger {
                fingers += 1;
            } else if !found.contains(&role.to_string()) {
                found.push(role.to_string());
            }
        }
    }
    let missing: Vec<String> = CORE_ROLES.iter().chain(CORE_ROLES_EXTRA.iter()).filter(|r| !found.iter().any(|f| f == *r)).map(|r| r.to_string()).collect();
    let map = crate::anim_gltf::map_morph_targets_to_channels(&ch.morph_target_names);
    let mut present = [false; 52];
    for (i, name) in ch.morph_target_names.iter().enumerate() {
        if let Some(c) = crate::character_ai::FACS_CHANNELS.iter().position(|c| c.eq_ignore_ascii_case(name)) {
            if map.get(i).copied().flatten() == Some(c) {
                present[c] = true;
            }
        }
    }
    let arkit_mapped = present.iter().filter(|p| **p).count();
    let arkit_missing = crate::character_ai::FACS_CHANNELS.iter().enumerate().filter(|(i, _)| !present[*i]).map(|(_, n)| *n).collect();
    DigitalHumanReport {
        body_ready: missing.is_empty(),
        face_ready: arkit_mapped >= 40,
        roles_found: found,
        roles_missing: missing,
        finger_bones: fingers,
        arkit_mapped,
        arkit_missing,
        extra_morph_targets: ch.morph_target_names.len() - arkit_mapped.min(ch.morph_target_names.len()),
        has_skinned_mesh: ch.mesh.is_some(),
        vertex_count: ch.mesh.as_ref().map_or(0, |m| m.positions.len()),
    }
}

/// Body proportions as multipliers on the character as imported.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Proportions {
    pub height: f32,
    pub legs: f32,
    pub arms: f32,
    pub shoulders: f32,
}

impl Default for Proportions {
    fn default() -> Self {
        Self { height: 1.0, legs: 1.0, arms: 1.0, shoulders: 1.0 }
    }
}

fn bone_scale(role: Option<&str>, p: &Proportions) -> Vec3 {
    let r = role.unwrap_or("");
    let mut s = Vec3::splat(p.height);
    if r.ends_with("thigh") || r.ends_with("shin") || r.ends_with("foot") || r.ends_with("toe") {
        s *= p.legs;
    }
    if r.ends_with("upper_arm") || r.ends_with("forearm") || r.ends_with("hand") {
        s *= p.arms;
    }
    if r.ends_with("shoulder") || r.ends_with("upper_arm") {
        s.x *= p.shoulders;
    }
    s
}

/// Re-proportion `ch`: rest translations of the bones are scaled per role, the inverse bind
/// matrices follow, and the skinned mesh is re-posed with linear blend skinning from the old
/// rest pose to the new one so the surface follows the bones. Morph deltas scale with height.
pub fn reproportion(ch: &GltfCharacter, p: &Proportions) -> GltfCharacter {
    let old = &ch.skeleton;
    let mut skel: Skeleton = old.clone();
    for j in &mut skel.joints {
        let role = canonical_mixamo_role(&normalize_mixamo_bone_name(&j.name)).map(|r| r.0);
        j.rest_translation *= bone_scale(role, p);
    }
    let rest: Vec<JointPose> = skel.rest_poses();
    let new_world = skel.compute_world_matrices(&rest);
    skel.inverse_bind_matrices = new_world.iter().map(|m| m.inverse()).collect();

    let old_world = old.compute_world_matrices(&old.rest_poses());
    let mut out = ch.clone();
    out.skeleton = skel;
    if let Some(mesh) = &mut out.mesh {
        // skin matrix from the old rest space to the new rest space, per joint
        let m: Vec<Mat4> = (0..old.joints.len()).map(|i| new_world[i] * old_world[i].inverse()).collect();
        for v in 0..mesh.positions.len() {
            let (mut pos, mut nor) = (Vec3::ZERO, Vec3::ZERO);
            let (pp, nn) = (Vec3::from_array(mesh.positions[v]), Vec3::from_array(mesh.normals.get(v).copied().unwrap_or([0.0, 1.0, 0.0])));
            for k in 0..4 {
                let w = mesh.weights[v][k];
                if w <= 0.0 {
                    continue;
                }
                let mat = m[(mesh.joints[v][k] as usize).min(m.len() - 1)];
                pos += mat.transform_point3(pp) * w;
                nor += mat.transform_vector3(nn) * w;
            }
            mesh.positions[v] = pos.to_array();
            if mesh.normals.len() > v {
                mesh.normals[v] = nor.try_normalize().unwrap_or(Vec3::Y).to_array();
            }
        }
        for d in &mut mesh.morph_deltas {
            let GltfMorphDelta { pos, .. } = d;
            for c in pos.iter_mut() {
                *c *= p.height;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim_gltf::{load_gltf_character, GltfSkinMesh, ProceduralGlb};

    fn character(morphs: &[&str]) -> GltfCharacter {
        let mut g = ProceduralGlb::humanoid(1.0);
        g.morph_names = morphs.iter().map(|s| s.to_string()).collect();
        load_gltf_character(&g.to_glb(), &|_| None).unwrap()
    }

    #[test]
    fn report_lists_missing_roles_and_facial_coverage() {
        let ch = character(&["jawOpen", "mouthSmileLeft", "browInnerUp", "customCorrective"]);
        let r = analyze(&ch);
        assert!(r.body_ready, "missing {:?}", r.roles_missing);
        assert!(!r.face_ready);
        assert_eq!(r.arkit_mapped, 3);
        assert_eq!(r.extra_morph_targets, 1);
        assert!(r.arkit_missing.contains(&"eyeBlinkLeft") && !r.arkit_missing.contains(&"jawOpen"));
        let all: Vec<&str> = crate::character_ai::FACS_CHANNELS.to_vec();
        let full = analyze(&character(&all));
        assert!(full.face_ready && full.arkit_missing.is_empty());

        let mut broken = character(&[]);
        broken.skeleton.joints[4].name = "Zzz".into();
        let r = analyze(&broken);
        assert!(!r.body_ready && r.roles_missing == vec!["head".to_string()]);
    }

    #[test]
    fn reproportion_scales_limbs_and_the_mesh_follows_its_bones() {
        let mut ch = character(&[]);
        ch.mesh = Some(GltfSkinMesh {
            positions: vec![[0.0, 1.0, 0.0], [-0.1, 0.05, 0.0], [0.0, 0.5, 0.0]],
            normals: vec![[0.0, 1.0, 0.0]; 3],
            uvs: vec![[0.0; 2]; 3],
            tangents: vec![[1.0, 0.0, 0.0, 1.0]; 3],
            indices: vec![0, 1, 2],
            joints: vec![[0, 0, 0, 0], [7, 0, 0, 0], [5, 6, 0, 0]],
            weights: vec![[1.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0], [0.5, 0.5, 0.0, 0.0]],
            morph_deltas: vec![],
        });
        let before = ch.skeleton.compute_world_matrices(&ch.skeleton.rest_poses());
        let out = reproportion(&ch, &Proportions { height: 1.0, legs: 1.3, arms: 0.8, shoulders: 1.0 });
        let after = out.skeleton.compute_world_matrices(&out.skeleton.rest_poses());
        // legs 30% longer: the foot is further below the hips and the hips stay put
        let leg = |w: &[Mat4]| w[0].w_axis.y - w[7].w_axis.y;
        assert!((leg(&after) / leg(&before) - 1.3).abs() < 0.02, "{} {}", leg(&before), leg(&after));
        // the left-foot vertex moved with the foot (rigidly), the hips vertex did not
        let mesh = out.mesh.as_ref().unwrap();
        let foot_delta = Vec3::from_array(mesh.positions[1]) - Vec3::from_array(ch.mesh.as_ref().unwrap().positions[1]);
        let want = (after[7].w_axis - before[7].w_axis).truncate();
        assert!(foot_delta.distance(want) < 1.0e-4, "{foot_delta:?} vs {want:?}");
        assert!(Vec3::from_array(mesh.positions[0]).distance(Vec3::new(0.0, 1.0, 0.0)) < 1.0e-5);
        // bind pose is consistent: world * inverse bind is identity at the new rest pose
        for (w, ibm) in after.iter().zip(&out.skeleton.inverse_bind_matrices) {
            assert!((*w * *ibm).abs_diff_eq(Mat4::IDENTITY, 1.0e-4));
        }
        // arms shrank
        let arm = |w: &[Mat4]| (w[11].w_axis - w[13].w_axis).truncate().length();
        assert!(arm(&after) < arm(&before) * 0.85);
    }
}
