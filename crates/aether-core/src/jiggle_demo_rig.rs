//! A skinned test character with a six-bone ponytail, built in code so the jiggle runtime has a
//! real rig to run on in the player, the editor and the tests.
//!
//! The rig is the 22-joint `biped_shooter` humanoid plus six extra joints hanging off the back of
//! the head (`Pony_0` is the pinned root, `Pony_1..5` swing). The humanoid skinned-mesh builder
//! already wraps unknown extra joints in capsules, so the same mesh code that skins the body skins
//! the ponytail. Use the preset name [`PRESET`] with `SmartAnimComponent::preset`.

use crate::anim_editor::AnimEditorState;
use crate::animation::{Joint, Skeleton};
use crate::jiggle_runtime::JiggleComponent;
use crate::world_doc::{
    EntityId, LightDef, LightKind, MeshRef, SmartAnimComponent, UnifiedScene, WeatherState,
};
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
            "stiffness": 0.03,
            "damping": 0.8,
            "drag": 8.0,
            "inertia": 1.0,
            "gravity_scale": 0.6,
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

/// Entity id of the ponytail character in [`demo_scene`].
pub const DEMO_CHARACTER: EntityId = EntityId(2);

/// The demo level: a ground slab, a sun, and the ponytail character with its jiggle component.
/// `scenes/jiggle_demo.aether` is this scene written out (see the `committed_demo_scene` test).
pub fn demo_scene() -> UnifiedScene {
    let mut scene = UnifiedScene::new("JiggleDemo");
    scene.weather = WeatherState {
        preset: "Clear".into(),
        time_of_day_hour: 10.5,
        wind_speed: 0.0,
        ..WeatherState::default()
    };
    let ground_mat = scene.alloc_material("DarkSlateFloor");
    if let Some(m) = scene.materials.get_mut(&ground_mat) {
        m.base_color = [0.30, 0.33, 0.30, 1.0];
        m.roughness = 0.85;
    }
    let ground = scene.spawn("GroundPlane");
    if let Some(e) = scene.get_mut(ground) {
        e.transform.translation = [0.0, -0.2, 0.0];
        e.transform.scale = [60.0, 0.4, 30.0];
        e.material = Some(ground_mat);
        e.tags.insert("ground".into());
        e.mesh = Some(MeshRef {
            asset_path: "primitive:cube".into(),
            bounds_min: [-0.5; 3],
            bounds_max: [0.5; 3],
            ..MeshRef::default()
        });
    }
    let hero = scene.spawn("PonytailHero");
    debug_assert_eq!(hero, DEMO_CHARACTER);
    if let Some(e) = scene.get_mut(hero) {
        e.tags.insert("hero".into());
        e.smart_anim = Some(SmartAnimComponent {
            preset: PRESET.into(),
            motion_matching: false,
            ..SmartAnimComponent::default()
        });
        e.jiggle = Some(JiggleComponent {
            document: Some(ponytail_document()),
            ..JiggleComponent::default()
        });
    }
    let sun = scene.spawn("Sun");
    if let Some(e) = scene.get_mut(sun) {
        e.transform.translation = [6.0, 11.0, 6.0];
        e.transform.rotation = Quat::from_euler(glam::EulerRot::YXZ, 2.5, -0.9, 0.0).to_array();
        e.tags.insert("light".into());
        e.light = Some(LightDef {
            kind: LightKind::Directional,
            intensity: 3.6,
            color: [1.0, 0.95, 0.86],
            ..LightDef::default()
        });
    }
    scene
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jiggle_runtime::{validate_for_skeleton, JiggleComponent};

    #[test]
    fn committed_demo_scene_matches_the_builder_and_validates() {
        let built = demo_scene().to_aether_text();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenes/jiggle_demo.aether");
        if std::env::var_os("AETHER_WRITE_JIGGLE_SCENE").is_some() {
            std::fs::write(&path, &built).unwrap();
        }
        let on_disk = std::fs::read_to_string(&path).expect("scenes/jiggle_demo.aether exists");
        assert_eq!(
            on_disk.replace("\r\n", "\n"),
            built.replace("\r\n", "\n")
        );
        let scene = UnifiedScene::from_aether_text(&on_disk).unwrap();
        let hero = scene.get(DEMO_CHARACTER).unwrap();
        let comp = hero.jiggle.as_ref().unwrap();
        let diags = crate::jiggle_runtime::scene_jiggle_diagnostics(
            &scene,
            &|_| Some(ponytail_skeleton()),
            &|_| None,
        );
        assert!(diags.is_empty(), "{diags:?}");
        assert!(comp.resolve(&|_| None).is_ok());
    }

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
