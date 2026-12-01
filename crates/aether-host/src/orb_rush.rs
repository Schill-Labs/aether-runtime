//! Loads the same Orb Rush scene as the browser into the native render loop.

use aether_agent::{get_scene, ToolRuntime};
use aether_render::{Camera, MeshInstance, TemporalInstance};
use glam::{EulerRot, Quat, Vec3};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const SCENE: &str = "agent_demo";
const FALLBACK_MATERIAL: &str = "metal_dark";
const MATERIALS: &str = include_str!("../../../src/engine/render/materials.json");

#[derive(Clone, Copy, Debug)]
struct Material {
    albedo: [f32; 3],
    metallic: f32,
    roughness: f32,
}

/// Native Orb Rush simulation and its live renderer projection.
///
/// Instance IDs belong to this scene run. Reset temporal history when replacing the run.
/// The native mesh lane draws cube proxies with the authored transforms and PBR values.
pub struct OrbRushScene {
    runtime: ToolRuntime,
    materials: BTreeMap<String, Material>,
    player_id: u64,
    goal_id: u64,
}

impl OrbRushScene {
    pub fn load() -> Result<Self, String> {
        let scene = get_scene(SCENE).ok_or("Orb Rush scene is not bundled")?;
        let materials = load_materials()?;
        let mut runtime = ToolRuntime::new();
        runtime.call("boot_playable", json!({ "goal": "orb rush" }))?;
        if runtime.world.scene != scene.name || runtime.world.size() != scene.entities.len() {
            return Err("Orb Rush boot did not load the bundled scene".into());
        }

        let bindings: Vec<_> = runtime
            .world
            .values()
            .zip(&scene.entities)
            .map(|(entity, source)| {
                if entity.name != source.name {
                    return Err(format!("Orb Rush entity order changed at {}", source.name));
                }
                Ok((entity.id, source.material.as_deref()))
            })
            .collect::<Result<_, _>>()?;
        for (id, material) in bindings {
            if let Some(material) = material {
                if !materials.contains_key(material) {
                    return Err(format!("Unknown Orb Rush material {material}"));
                }
                runtime.call("set_material", json!({ "id": id, "material": material }))?;
            }
        }

        let player_id = runtime
            .world
            .tagged("player")
            .next()
            .ok_or("Orb Rush has no player")?
            .id;
        let goal_id = runtime
            .world
            .tagged("goal")
            .next()
            .ok_or("Orb Rush has no goal")?
            .id;
        let boot_yaw = runtime.world.camera.yaw;
        runtime.call("possess", json!({ "id": player_id }))?;
        runtime.call("set_camera", json!({ "yaw": boot_yaw }))?;

        Ok(Self {
            runtime,
            materials,
            player_id: player_id as u64,
            goal_id: goal_id as u64,
        })
    }

    pub fn runtime(&self) -> &ToolRuntime {
        &self.runtime
    }

    pub fn runtime_mut(&mut self) -> &mut ToolRuntime {
        &mut self.runtime
    }

    pub fn player_id(&self) -> u64 {
        self.player_id
    }

    pub fn goal_id(&self) -> u64 {
        self.goal_id
    }

    pub fn camera(&self) -> Camera {
        let view = self.runtime.world.camera;
        let eye = Vec3::new(view.x, view.y, view.z);
        let rotation = Quat::from_euler(EulerRot::YXZ, view.yaw, view.pitch, 0.0);
        Camera {
            eye: eye.to_array(),
            target: (eye + rotation * Vec3::NEG_Z).to_array(),
            up: Vec3::Y.to_array(),
            // Browser FlyCamera projection.
            fovy_deg: 65.0,
            znear: 0.1,
            zfar: 400.0,
        }
    }

    pub fn temporal_instances(&self) -> Vec<TemporalInstance> {
        let fallback = self.materials[FALLBACK_MATERIAL];
        self.runtime
            .world
            .values()
            .map(|entity| {
                let material = self
                    .runtime
                    .entity_material(entity.id)
                    .and_then(|name| self.materials.get(name))
                    .copied()
                    .unwrap_or(fallback);
                TemporalInstance {
                    id: entity.id as u64,
                    mesh: MeshInstance {
                        position: [entity.x, entity.y, entity.z],
                        scale: entity.scale,
                        yaw: entity.yaw,
                        albedo: material.albedo,
                        metallic: material.metallic,
                        roughness: material.roughness,
                    },
                }
            })
            .collect()
    }
}

fn load_materials() -> Result<BTreeMap<String, Material>, String> {
    let definitions: BTreeMap<String, Value> =
        serde_json::from_str(MATERIALS).map_err(|error| format!("Orb Rush materials: {error}"))?;
    if !definitions.contains_key(FALLBACK_MATERIAL) {
        return Err("Orb Rush material palette has no default".into());
    }

    definitions
        .into_iter()
        .map(|(name, definition)| {
            let color = definition["color"]
                .as_str()
                .and_then(|value| value.strip_prefix('#'))
                .filter(|hex| hex.len() == 6)
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .ok_or_else(|| format!("Invalid PBR color for {name}"))?;
            let fraction = |field: &str| {
                definition[field]
                    .as_f64()
                    .filter(|value| (0.0..=1.0).contains(value))
                    .map(|value| value as f32)
                    .ok_or_else(|| format!("Invalid PBR {field} for {name}"))
            };
            let rgb =
                [16, 8, 0].map(|shift| srgb_to_linear(((color >> shift) & 0xff) as f32 / 255.0));
            let material = Material {
                albedo: rgb,
                metallic: fraction("metalness")?,
                roughness: fraction("roughness")?,
            };
            Ok((name, material))
        })
        .collect()
}

fn srgb_to_linear(color: f32) -> f32 {
    if color <= 0.04045 {
        color / 12.92
    } else {
        ((color + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_agent::SceneDoc;

    const MANIFEST: &str = include_str!("../../../public/scenes/agent_demo.json");

    #[test]
    fn orb_rush_native_projection_matches_browser_manifest_and_export() {
        let source: SceneDoc = serde_json::from_str(MANIFEST).unwrap();
        let mut scene = OrbRushScene::load().unwrap();
        assert_eq!(scene.runtime.world.scene, source.name);
        let output = scene
            .runtime_mut()
            .call("editor_export", json!({}))
            .unwrap();
        let exported: SceneDoc = serde_json::from_value(output).unwrap();
        let instances = scene.temporal_instances();

        assert_eq!(instances.len(), source.entities.len());
        for (((mesh, entity), expected), exported) in instances
            .iter()
            .zip(scene.runtime.world.values())
            .zip(&source.entities)
            .zip(&exported.entities)
        {
            assert_eq!(entity.name, expected.name);
            assert_eq!(mesh.id, entity.id as u64);
            assert_eq!(mesh.mesh.position, expected.position.unwrap_or_default());
            assert_eq!(mesh.mesh.yaw, expected.yaw.unwrap_or_default());
            assert_eq!(mesh.mesh.scale, expected.scale.unwrap_or(1.0));
            assert_eq!(exported.name, expected.name);
            assert_eq!(exported.prefab, expected.prefab);
            assert_eq!(exported.material, expected.material);
            assert_eq!(exported.position, expected.position);
            for tag in expected.tags.iter().flatten() {
                assert!(entity.tags.contains(tag));
            }
        }
        assert_eq!(
            scene.runtime.world.tagged("player").next().unwrap().id as u64,
            scene.player_id()
        );
        assert_eq!(
            scene.runtime.world.tagged("goal").next().unwrap().id as u64,
            scene.goal_id()
        );

        let goal = instances
            .iter()
            .find(|mesh| mesh.id == scene.goal_id())
            .unwrap();
        assert_eq!(goal.mesh.metallic, 0.65);
        assert_eq!(goal.mesh.roughness, 0.16);
        assert!((goal.mesh.albedo[0] - 0.9047).abs() < 0.001);
        let camera = scene.camera();
        assert_eq!(camera.eye, [0.0, 1.7, 10.0]);
        assert!((camera.target[2] - (10.0 - 0.25_f32.cos())).abs() < 1e-6);
        assert!((camera.target[1] - (1.7 - 0.25_f32.sin())).abs() < 1e-6);
    }

    #[test]
    fn orb_rush_native_projection_tracks_player_and_camera_to_goal() {
        let mut scene = OrbRushScene::load().unwrap();
        let initial = scene.temporal_instances();
        let start = scene.runtime_mut().call("check_goal", json!({})).unwrap();
        assert_eq!(start["won"], false);

        scene
            .runtime_mut()
            .call("inject_key", json!({ "code": "KeyW", "down": true }))
            .unwrap();
        let mut won = false;
        for _ in 0..40 {
            scene
                .runtime_mut()
                .call("sim_step", json!({ "seconds": 0.1 }))
                .unwrap();
            let result = scene.runtime_mut().call("check_goal", json!({})).unwrap();
            if result["won"] == true {
                won = true;
                break;
            }
        }
        scene
            .runtime_mut()
            .call("inject_key", json!({ "code": "KeyW", "down": false }))
            .unwrap();
        assert!(won, "native simulation never reached the Orb Rush goal");

        let after = scene.temporal_instances();
        assert_eq!(initial.len(), after.len());
        for (before, current) in initial.iter().zip(&after) {
            assert_eq!(before.id, current.id);
        }
        let player = after
            .iter()
            .find(|mesh| mesh.id == scene.player_id())
            .unwrap();
        assert!(player.mesh.position[2] < 0.0);
        assert!((scene.camera().eye[2] - player.mesh.position[2]).abs() < 1e-5);
        assert!((scene.camera().eye[0] - player.mesh.position[0]).abs() < 1e-5);
        let goal_before = initial
            .iter()
            .find(|mesh| mesh.id == scene.goal_id())
            .unwrap();
        let goal_after = after
            .iter()
            .find(|mesh| mesh.id == scene.goal_id())
            .unwrap();
        assert_eq!(goal_before.mesh.position, goal_after.mesh.position);
    }
}
