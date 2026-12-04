//! Content catalog (scenes, prefabs, materials, moods).

use crate::world::{Camera, World};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const MATERIALS: &[&str] = &[
    "metal_dark",
    "gold_emit",
    "teal_glass",
    "ember",
    "ice",
    "ceramic",
];

pub const CLIPS: &[&str] = &["idle_bob", "spin", "pulse", "orbit_yaw"];

pub const MOODS: &[&str] = &["dusk", "neon", "storm", "ember", "crystal"];

pub const PREFABS: &[&str] = &[
    "monolith", "crystal", "orb", "tower", "knot", "spire", "arch", "drone", "gltf",
];


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneEntityDoc {
    pub name: String,
    pub prefab: String,
    #[serde(default)]
    pub material: Option<String>,
    #[serde(default)]
    pub position: Option<[f32; 3]>,
    #[serde(default)]
    pub yaw: Option<f32>,
    #[serde(default)]
    pub scale: Option<f32>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneInstances {
    pub count: u32,
    #[serde(default)]
    pub radius: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneDoc {
    pub version: u32,
    pub name: String,
    pub mood: String,
    #[serde(default)]
    pub camera: Option<Value>,
    pub entities: Vec<SceneEntityDoc>,
    #[serde(default)]
    pub instances: Option<SceneInstances>,
}

fn scenes_map() -> &'static BTreeMap<String, SceneDoc> {
    static SCENES: OnceLock<BTreeMap<String, SceneDoc>> = OnceLock::new();
    SCENES.get_or_init(|| {
        let mut scenes: BTreeMap<String, SceneDoc> =
            serde_json::from_str(include_str!("../data/scenes.json")).expect("embedded scenes.json");
        let orb_rush: SceneDoc =
            serde_json::from_str(include_str!("../../../public/scenes/agent_demo.json"))
                .expect("bundled Orb Rush scene");
        scenes.insert(orb_rush.name.clone(), orb_rush);
        scenes
    })
}

pub fn list_scene_names() -> Vec<&'static str> {
    scenes_map().keys().map(|s| s.as_str()).collect()
}

pub fn get_scene(name: &str) -> Option<&'static SceneDoc> {
    scenes_map().get(name)
}

/// Apply a scene doc: wipe props, spawn entities, set mood/scene/instances/camera.
pub fn apply_scene(world: &mut World, doc: &SceneDoc) -> usize {
    world.clear_all();
    world.mood = doc.mood.clone();
    world.scene = doc.name.clone();
    world.instances = doc.instances.as_ref().map(|i| i.count).unwrap_or(0);
    if let Some(cam) = &doc.camera {
        world.camera = Camera {
            x: cam.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
            y: cam.get("y").and_then(|v| v.as_f64()).unwrap_or(4.5) as f32,
            z: cam.get("z").and_then(|v| v.as_f64()).unwrap_or(14.0) as f32,
            yaw: cam.get("yaw").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
            pitch: cam.get("pitch").and_then(|v| v.as_f64()).unwrap_or(-0.2) as f32,
        };
    }

    for ent in &doc.entities {
        let [x, y, z] = ent.position.unwrap_or([0.0, 0.0, 0.0]);
        let scale = ent.scale.unwrap_or(1.0).clamp(0.1, 8.0);
        let yaw = ent.yaw.unwrap_or(0.0);
        let mut tags = vec![ent.prefab.clone()];
        if let Some(extra) = &ent.tags {
            tags.extend(extra.iter().cloned());
        }
        world.spawn(ent.name.clone(), tags, x, y, z, yaw, scale);
    }
    doc.entities.len()
}

fn round3(n: f32) -> f32 {
    (n * 1000.0).round() / 1000.0
}

fn prefab_of(e: &crate::world::Entity) -> String {
    for p in PREFABS {
        if e.tags.contains(*p) {
            return (*p).to_string();
        }
    }
    e.name.clone()
}

/// Export world as SceneDoc JSON (TS `Editor.exportScene` / `editor_export` parity).
pub fn export_scene(
    world: &World,
    name: &str,
    materials: &std::collections::BTreeMap<i32, String>,
) -> SceneDoc {
    let entities: Vec<SceneEntityDoc> = world
        .values()
        .map(|e| {
            let prefab = prefab_of(e);
            let tags: Vec<String> = e
                .tags
                .iter()
                .filter(|t| t.as_str() != "prop" && t.as_str() != prefab.as_str())
                .cloned()
                .collect();
            SceneEntityDoc {
                name: e.name.clone(),
                prefab,
                material: materials.get(&e.id).cloned(),
                position: Some([round3(e.x), round3(e.y), round3(e.z)]),
                yaw: Some(round3(e.yaw)),
                scale: Some(round3(e.scale)),
                tags: if tags.is_empty() { None } else { Some(tags) },
            }
        })
        .collect();
    SceneDoc {
        version: 1,
        name: name.to_string(),
        mood: world.mood.clone(),
        camera: None,
        entities,
        instances: if world.instances > 0 {
            Some(SceneInstances {
                count: world.instances,
                radius: None,
            })
        } else {
            None
        },
    }
}

pub fn list_catalog(tools: &[&str]) -> Value {
    list_catalog_with_prefabs(tools, &[])
}

/// `extra_prefabs` = paid-store ids registered via convert_*/import_paid_pack.
pub fn list_catalog_with_prefabs(tools: &[&str], extra_prefabs: &[String]) -> Value {
    let mut prefabs: Vec<Value> = PREFABS.iter().map(|p| json!(*p)).collect();
    for p in extra_prefabs {
        if !PREFABS.contains(&p.as_str()) && !prefabs.iter().any(|v| v.as_str() == Some(p)) {
            prefabs.push(json!(p));
        }
    }
    json!({
        "scope": "aether-runtime-v0",
        "runtime": "aether-agent-native",
        "scenes": list_scene_names(),
        "scene_files": "embedded + /scenes/*.json",
        "prefabs": prefabs,
        "paid_packs": extra_prefabs,
        "materials": MATERIALS,
        "clips": CLIPS,
        "moods": MOODS,
        "tools": tools,
        "default_agent_entry": "run_plan",
        // Agent SoA catalog wedge — not Bevy plugin parity (see ecs_catalog tool).
        "ecs": crate::ecs_catalog::ecs_catalog_summary(),
        "paid_store": {
            "tools": ["convert_unity_pack", "convert_unreal_export", "import_paid_pack"],
            "accepts": ["gltf", "glb", "fbx", "png", "jpg", "ktx2"],
            "refuses": ["uasset", "umap", "unitypackage", "pak", "assetbundle"],
            "license": "User-owned purchases + official editor export only — no DRM crack",
        },
        "game_port": {
            "tools": [
                "scene_port",
                "blueprint_latch",
                "gdscript_map",
                "bevy_schedule_bridge",
                "game_port",
            ],
            "refuses": ["uasset", "umap", "unitypackage", "dll", "pak"],
            "license": "Legal structure export only — no DRM/binary decompile",
        },
    })
}

/// Recorded intent-weave figures reported by `weave_stats`. These are constants from an
/// earlier external bench run, not values measured by the running tool surface.
#[derive(Debug, Clone, Copy)]
pub struct BenchMetrics {
    pub intent_weave_add_latency_ms: f64,
    pub intent_weave_present_fps: f64,
}

impl Default for BenchMetrics {
    fn default() -> Self {
        Self {
            intent_weave_add_latency_ms: 3.7,
            intent_weave_present_fps: 270.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenes_embedded() {
        let names = list_scene_names();
        assert!(names.contains(&"atrium"));
        assert!(names.contains(&"arena"));
        assert!(names.contains(&"vault"));
        let doc = get_scene("neon_yard").unwrap();
        assert_eq!(doc.mood, "neon");
        assert!(!doc.entities.is_empty());
    }

    #[test]
    fn catalog_lists_tools_and_has_no_competitive_claims() {
        let cat = list_catalog(&["ping"]);
        assert_eq!(cat["tools"][0], "ping");
        assert!(cat.get("wins_at").is_none());
        assert!(cat.get("completion_bar").is_none());
    }
}
