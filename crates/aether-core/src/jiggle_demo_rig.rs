//! A skinned test character with a six-bone ponytail, built in code so the jiggle runtime has a
//! real rig to run on in the player, the editor and the tests.
//!
//! The rig is the 22-joint `biped_shooter` humanoid plus six extra joints hanging off the back of
//! the head (`Pony_0` is the pinned root, `Pony_1..5` swing). The humanoid skinned-mesh builder
//! already wraps unknown extra joints in capsules, so the same mesh code that skins the body skins
//! the ponytail. Use the preset name [`PRESET`] with `SmartAnimComponent::preset`.

use crate::anim_editor::AnimEditorState;
use crate::animation::{Joint, Skeleton};
use glam::{Mat4, Quat, Vec3};

/// `SmartAnimComponent::preset` name that builds this character.
pub const PRESET: &str = "biped_ponytail";

/// Index of the pinned ponytail root (the chain is `FIRST_PONY_BONE..FIRST_PONY_BONE + 6`).
pub const FIRST_PONY_BONE: usize = 22;
pub const PONY_BONES: usize = 6;
const HEAD: usize = 4;
const CHEST: usize = 2;
const SPINE: usize = 1;

/// The humanoid skeleton with the ponytail joints appended.
pub fn ponytail_skeleton() -> Skeleton {
    let mut editor = AnimEditorState::new();
    let _ = editor.load_preset("biped_shooter");
    let mut skeleton = editor.skeleton;
    debug_assert_eq!(skeleton.joints.len(), FIRST_PONY_BONE);
    for i in 0..PONY_BONES {
        let (parent, t) = if i == 0 {
            (HEAD, Vec3::new(0.0, 0.03, -0.12))
        } else {
            (FIRST_PONY_BONE + i - 1, Vec3::new(0.0, -0.085, -0.022))
        };
        skeleton.joints.push(Joint {
            name: format!("Pony_{i}"),
            parent: Some(parent),
            rest_translation: t,
            rest_rotation: Quat::IDENTITY,
            rest_scale: Vec3::ONE,
        });
    }
    let world = skeleton.compute_world_matrices(&skeleton.rest_poses());
    skeleton.inverse_bind_matrices = world.iter().map(Mat4::inverse).collect();
    skeleton
}

/// `aether.jiggle.v1` document for [`ponytail_skeleton`]: the ponytail chain, a weak wind, and
/// capsule colliders on the character's own head, neck and torso so the tail does not clip them.
pub fn ponytail_document() -> String {
    let bones: Vec<usize> = (FIRST_PONY_BONE..FIRST_PONY_BONE + PONY_BONES).collect();
    serde_json::json!({
        "schema": "aether.jiggle.v1",
        "fixed_dt": 1.0 / 60.0,
        "substeps": 4,
        "gravity": [0.0, -9.81, 0.0],
        "wind": [0.0, 0.0, 0.0],
        "wind_variation": 0.0,
        "teleport_distance": 2.5,
        "chains": [{
            "name": "ponytail",
            "preset": "hair",
            "bones": bones,
            "weight": 1.0,
            "lod_distance": 40.0,
            "stiffness": 0.06,
            "damping": 2.2,
            "drag": 1.4,
            "inertia": 0.9,
            "angle_limit_deg": 75.0,
        }],
        "colliders": [
            { "kind": "capsule", "bone": CHEST,
              "a": [0.0, -0.20, 0.0], "b": [0.0, 0.18, 0.0], "radius": 0.19 },
            { "kind": "capsule", "bone": SPINE,
              "a": [0.0, -0.10, 0.0], "b": [0.0, 0.14, 0.0], "radius": 0.17 },
            { "kind": "sphere", "bone": HEAD,
              "center": [0.0, 0.07, 0.0], "radius": 0.115 },
        ],
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jiggle_runtime::{validate_for_skeleton, JiggleComponent};

    #[test]
    fn ponytail_document_validates_against_its_skeleton() {
        let skeleton = ponytail_skeleton();
        assert_eq!(skeleton.joints.len(), FIRST_PONY_BONE + PONY_BONES);
        let comp = JiggleComponent {
            document: Some(ponytail_document()),
            ..JiggleComponent::default()
        };
        let cfg = comp.resolve(&|_| None).expect("document resolves");
        let report = validate_for_skeleton(&cfg, &skeleton);
        assert!(report.ok, "{report:?}");
    }
}
