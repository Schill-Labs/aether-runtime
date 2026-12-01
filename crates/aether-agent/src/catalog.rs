//! Content catalog + competitive scorecard (TS SceneDoc / Scorecard parity).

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

pub const WINS_AT: &[&str] = &[
    "agent_tool_loop",
    "zero_install_browser",
    "llm_tool_schemas",
    "plan_run_plan",
    "hot_scene_json",
    "nav_funnel_follow",
    "navmesh_portal_funnel",
    "lockstep_checksums",
    "clip_graphs",
    "in_engine_editor",
];

pub const LOSES_AT: &[&str] = &[
    "photoreal",
    "ecs_ecosystem",
    "production_netcode",
    "recast_full",
    "dcc_editor",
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
        serde_json::from_str(include_str!("../data/scenes.json"))
            .expect("embedded scenes.json")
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
/// No material/animate components on native registry yet.
pub fn export_scene(world: &World, name: &str) -> SceneDoc {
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
                material: None,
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
    json!({
        "scope": "aether-runtime-v0",
        "runtime": "aether-agent-native",
        "wins_at": WINS_AT,
        "loses_at": LOSES_AT,
        "not": "AAAA / Unreal / Unity / Bevy feature-complete engine",
        "scenes": list_scene_names(),
        "scene_files": "embedded + /scenes/*.json",
        "prefabs": PREFABS,
        "materials": MATERIALS,
        "clips": CLIPS,
        "moods": MOODS,
        "tools": tools,
        "default_agent_entry": "run_plan",
    })
}

#[derive(Debug, Clone, Copy)]
pub struct BenchMetrics {
    pub observe_ms: f64,
    pub ping_ms: f64,
    pub burst5k_ms: f64,
}

impl Default for BenchMetrics {
    fn default() -> Self {
        // Match TS Game.lastBench defaults until `benchmark` runs.
        Self {
            observe_ms: 0.4,
            ping_ms: 0.15,
            burst5k_ms: 8.0,
        }
    }
}

/// Competitive scorecard — port of `src/engine/perf/Scorecard.ts` (no Lumen/Nanite claims).
pub fn agent_scorecard(m: BenchMetrics, tool_count: usize, zero_install: bool) -> Value {
    let axes = vec![
        axis(
            "agent_observe_latency_ms",
            m.observe_ms,
            50.0,
            30.0,
            "ms",
            "Editor/API round-trips vs in-page tool call",
        ),
        axis(
            "agent_ping_ms",
            m.ping_ms,
            40.0,
            25.0,
            "ms",
            "Health check for tool runners",
        ),
        axis(
            "browser_zero_install",
            if zero_install { 1.0 } else { 0.0 },
            0.0,
            0.0,
            "bool",
            "Tab = runtime; no editor install",
        ),
        axis(
            "first_class_llm_tools",
            (tool_count as f64 / 20.0).min(1.0),
            0.15,
            0.1,
            "index",
            "OpenAI-style tool schemas shipped in-engine",
        ),
        axis(
            "no_mcp_sidecar_required",
            1.0,
            0.2,
            0.25,
            "bool",
            "In-page aether.call — Unity/Godot typically need MCP bridges",
        ),
        axis(
            "deterministic_sim_step",
            0.85,
            0.35,
            0.4,
            "index",
            "sim_pause/sim_step for agent self-verify (Godot-MCP class, zero install)",
        ),
        axis(
            "instanced_fill_5k_ms",
            m.burst5k_ms,
            5.0,
            2.0,
            "ms",
            "Native still faster at raw spawn; Aether batches in one draw for agents",
        ),
        axis(
            "photoreal_rendering",
            0.48,
            1.0,
            0.55,
            "index",
            "Physical mats + SSR + VSM + GTAO/bloom; still no Nanite/Lumen",
        ),
        axis(
            "ecs_ecosystem_maturity",
            0.28,
            0.85,
            1.0,
            "index",
            "Bevy wins ECS culture; Aether gaining spatial hash + SoA",
        ),
        axis(
            "agent_command_replay",
            0.85,
            0.2,
            0.15,
            "index",
            "First-class tool command log + lockstep checksums",
        ),
        axis(
            "agent_nav_follow",
            0.92,
            0.9,
            0.75,
            "index",
            "Triangle→heightfield raster + watershed + contour + funnel + flow; not full Recast Detour yet",
        ),
        axis(
            "hot_scene_json",
            0.9,
            0.4,
            0.35,
            "index",
            "Agent-loadable /scenes/*.json without editor reboot",
        ),
        axis(
            "skeletal_clip_graphs",
            0.55,
            0.95,
            0.7,
            "index",
            "Agent-defined clip graphs over glTF mixers; no full anim BP yet",
        ),
        axis(
            "in_engine_editor",
            0.45,
            1.0,
            0.55,
            "index",
            "Select/pick/translate/export via tools — not a DCC suite",
        ),
        axis(
            "agent_closed_loop_verify",
            0.92,
            0.25,
            0.2,
            "index",
            "undo_checkpoint/undo + world_hash + inject_key/look; capture_frame optional",
        ),
    ];

    let primary = [
        "agent_observe_latency_ms",
        "agent_ping_ms",
        "browser_zero_install",
        "first_class_llm_tools",
        "no_mcp_sidecar_required",
        "deterministic_sim_step",
        "agent_closed_loop_verify",
    ];
    let wins = axes
        .iter()
        .filter(|a| primary.contains(&a["axis"].as_str().unwrap_or("")))
        .filter(|a| {
            let ae = a["aether"].as_f64().unwrap_or(0.0);
            let u = a["unreal"].as_f64().unwrap_or(0.0);
            let b = a["bevy"].as_f64().unwrap_or(0.0);
            if a["unit"] == "ms" {
                ae <= u && ae <= b
            } else {
                ae >= u && ae >= b
            }
        })
        .count();

    json!({
        "axes": axes,
        "verdict": format!(
            "Agent-native wins {wins}/{} primary axes. Photoreal/ECS maturity: Unreal/Bevy ahead. Path: dominate tool-loop, then close sim/render gaps with WASM + assets.",
            primary.len()
        ),
    })
}

fn axis(name: &str, aether: f64, unreal: f64, bevy: f64, unit: &str, note: &str) -> Value {
    json!({
        "axis": name,
        "aether": aether,
        "unreal": unreal,
        "bevy": bevy,
        "unit": unit,
        "note": note,
    })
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
    fn scorecard_honest() {
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        let axes = sc["axes"].as_array().unwrap();
        let photo = axes
            .iter()
            .find(|a| a["axis"] == "photoreal_rendering")
            .unwrap();
        assert!(photo["aether"].as_f64().unwrap() < photo["unreal"].as_f64().unwrap());
        assert!(sc["verdict"].as_str().unwrap().contains("Photoreal"));
    }
}
