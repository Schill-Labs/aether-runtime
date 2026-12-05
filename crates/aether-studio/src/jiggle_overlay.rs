//! Live jiggle preview for the editor viewport.
//!
//! Studio's viewport has no per-frame character animation of its own, so this keeps one
//! [`JiggleRig`] per entity that carries a jiggle component and a known skeleton, drives it from the
//! entity's world transform over the rest pose (move the character, or let play-in-editor move it,
//! and the chains lag and swing), and hands the chain, collider and wind primitives to the viewport
//! overlay. A rig is rebuilt the moment the component changes, so edits in the details panel show
//! at once, while playing too.

use aether_core::animation::JointPose;
use aether_core::jiggle::JiggleDebugPrim;
use aether_core::jiggle_runtime::{
    skeleton_of_entity, JiggleActor, JiggleComponent, JiggleEnv, JiggleRig,
};
use aether_core::world_doc::{EntityId, UnifiedScene};
use glam::{Mat4, Vec3};
use std::collections::BTreeMap;

struct Entry {
    component: JiggleComponent,
    preset: String,
    rig: Option<JiggleRig>,
    /// Why the component could not be simulated, shown in the details panel's status line.
    error: Option<String>,
    rest: Vec<JointPose>,
    scratch: Vec<JointPose>,
}

/// One rig per jiggling entity.
#[derive(Default)]
pub struct JiggleOverlay {
    entries: BTreeMap<EntityId, Entry>,
}

impl JiggleOverlay {
    /// True when at least one rig is simulating (the viewport must keep drawing).
    pub fn active(&self) -> bool {
        self.entries.values().any(|e| e.rig.is_some())
    }

    /// Diagnostics of components that could not be simulated.
    pub fn errors(&self) -> Vec<(EntityId, &str)> {
        self.entries
            .iter()
            .filter_map(|(id, e)| e.error.as_deref().map(|m| (*id, m)))
            .collect()
    }

    /// Advance every rig by `dt` seconds. `viewer` is the camera position for the LOD check.
    pub fn update(&mut self, scene: &UnifiedScene, dt: f32, viewer: Vec3) {
        self.entries.retain(|id, _| {
            scene
                .get(*id)
                .is_some_and(|e| e.jiggle.as_ref().is_some_and(|c| c.enabled))
        });
        let weather = &scene.weather;
        let wind = (weather.wind_speed > 1.0e-3).then(|| {
            let d = weather.wind_direction_xz;
            [d[0] * weather.wind_speed, 0.0, d[1] * weather.wind_speed]
        });
        for ent in scene.entities.values() {
            let Some(comp) = ent.jiggle.as_ref().filter(|c| c.enabled) else {
                continue;
            };
            let preset = ent
                .smart_anim
                .as_ref()
                .map(|s| s.preset.clone())
                .unwrap_or_default();
            let stale = self
                .entries
                .get(&ent.id)
                .is_none_or(|e| e.component != *comp || e.preset != preset);
            if stale {
                self.entries.insert(ent.id, Self::build(ent, comp, preset));
            }
            let Some(entry) = self.entries.get_mut(&ent.id) else {
                continue;
            };
            let Some(rig) = entry.rig.as_mut() else {
                continue;
            };
            let world = Mat4::from_cols_array_2d(&ent.world_matrix);
            let (_, rotation, position) = world.to_scale_rotation_translation();
            rig.env = JiggleEnv {
                wind,
                viewer_distance: viewer.distance(position),
            };
            entry.scratch.clone_from(&entry.rest);
            rig.apply_joint_poses(&mut entry.scratch, JiggleActor { position, rotation }, dt);
        }
    }

    fn build(ent: &aether_core::world_doc::UnifiedEntity, comp: &JiggleComponent, preset: String) -> Entry {
        let mut entry = Entry {
            component: comp.clone(),
            preset,
            rig: None,
            error: None,
            rest: Vec::new(),
            scratch: Vec::new(),
        };
        let Some(skeleton) = skeleton_of_entity(ent) else {
            entry.error = Some("no built-in skeleton for this entity, nothing to preview".into());
            return entry;
        };
        match JiggleRig::from_component(comp, &skeleton, &|_| None) {
            Ok(rig) => {
                entry.rest = skeleton.rest_poses();
                entry.scratch = entry.rest.clone();
                entry.rig = Some(rig);
            }
            Err(report) => {
                entry.error = report
                    .diagnostics
                    .first()
                    .map(|d| format!("{}: {}", d.code, d.message));
            }
        }
        entry
    }

    /// Chain, link and collider primitives of every rig, in world space.
    pub fn for_each_prims(&mut self, mut f: impl FnMut(EntityId, &[JiggleDebugPrim])) {
        for (id, entry) in &mut self.entries {
            if let Some(rig) = entry.rig.as_mut() {
                f(*id, rig.debug_prims());
            }
        }
    }

    /// The simulated position of one chain bone (tests, status line).
    pub fn bone_position(&self, id: EntityId, chain: usize, index: usize) -> Option<Vec3> {
        self.entries.get(&id)?.rig.as_ref()?.bone_position(chain, index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::jiggle_demo_rig::{demo_scene, DEMO_CHARACTER};

    fn moved(scene: &mut UnifiedScene, x: f32) {
        scene.get_mut(DEMO_CHARACTER).unwrap().transform.translation[0] = x;
        scene.propagate_transforms();
    }

    #[test]
    fn rigs_follow_the_entity_and_lag_when_it_moves() {
        let mut scene = demo_scene();
        let mut overlay = JiggleOverlay::default();
        for _ in 0..240 {
            overlay.update(&scene, 1.0 / 60.0, Vec3::new(0.0, 1.5, 4.0));
        }
        assert!(overlay.active());
        let rest_tip = overlay.bone_position(DEMO_CHARACTER, 0, 5).unwrap();
        let mut min_offset = f32::MAX;
        for f in 0..20 {
            moved(&mut scene, f as f32 * 0.04);
            overlay.update(&scene, 1.0 / 60.0, Vec3::new(0.0, 1.5, 4.0));
            let tip = overlay.bone_position(DEMO_CHARACTER, 0, 5).unwrap();
            min_offset = min_offset.min(tip.x - f as f32 * 0.04);
        }
        // the tail hangs at some offset behind the character; moving makes it trail further
        assert!(
            min_offset < rest_tip.x - 0.03,
            "tip trails the moving character: offset {min_offset} vs rest {}",
            rest_tip.x
        );
        let mut lines = 0;
        let mut colliders = 0;
        overlay.for_each_prims(|_, prims| {
            for p in prims {
                match p {
                    JiggleDebugPrim::Line { .. } => lines += 1,
                    JiggleDebugPrim::Sphere { .. } | JiggleDebugPrim::Capsule { .. } => colliders += 1,
                    JiggleDebugPrim::Plane { .. } => {}
                }
            }
        });
        assert_eq!(lines, 5, "a six bone chain has five segments");
        assert_eq!(colliders, 3);
    }

    #[test]
    fn edits_rebuild_the_rig_and_bad_components_report_instead_of_panicking() {
        let mut scene = demo_scene();
        let mut overlay = JiggleOverlay::default();
        overlay.update(&scene, 1.0 / 60.0, Vec3::ZERO);
        assert!(overlay.errors().is_empty());
        // a document naming a joint the character does not have
        let bad = aether_core::jiggle_demo_rig::ponytail_document().replace("22", "400");
        scene.get_mut(DEMO_CHARACTER).unwrap().jiggle.as_mut().unwrap().document = Some(bad);
        overlay.update(&scene, 1.0 / 60.0, Vec3::ZERO);
        assert!(!overlay.active());
        assert_eq!(overlay.errors().len(), 1);
        // fixing it brings the rig back on the next frame
        scene.get_mut(DEMO_CHARACTER).unwrap().jiggle.as_mut().unwrap().document =
            Some(aether_core::jiggle_demo_rig::ponytail_document());
        overlay.update(&scene, 1.0 / 60.0, Vec3::ZERO);
        assert!(overlay.active());
        assert!(overlay.errors().is_empty());
        // removing the component drops the rig
        scene.get_mut(DEMO_CHARACTER).unwrap().jiggle = None;
        overlay.update(&scene, 1.0 / 60.0, Vec3::ZERO);
        assert!(!overlay.active());
    }
}
