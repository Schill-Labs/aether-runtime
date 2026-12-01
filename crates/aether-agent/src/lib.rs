//! Compact agent protocol + in-process tool dispatch — parity target for `/agent/tools.json`.

mod catalog;
mod compose;
mod dispatch;
mod hash;
mod plan;
mod undo;
mod world;

pub use catalog::{agent_scorecard, list_catalog, list_scene_names, BenchMetrics, SceneDoc};
pub use compose::compose;
pub use dispatch::ToolRuntime;
pub use hash::world_hash;
pub use plan::plan_goal;
pub use undo::{UndoEntry, UndoStack};
pub use world::{Camera, Entity, World, WorldSnap};

use schemars::{schema_for, JsonSchema};
use serde::{Deserialize, Serialize};

pub const PROTOCOL: &str = "aether.agent.v1";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ObserveArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub compact: bool,
}

fn default_limit() -> u32 {
    16
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpawnArgs {
    pub kind: SpawnKind,
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default)]
    pub z: f32,
    #[serde(default = "default_scale")]
    pub scale: f32,
    #[serde(default)]
    pub yaw: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default = "default_true")]
    pub spin: bool,
}

fn default_scale() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpawnKind {
    Monolith,
    Crystal,
    Orb,
    Tower,
    Knot,
    Spire,
    Arch,
    Drone,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SetTransformArgs {
    pub id: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UndoCheckpointArgs {
    #[serde(default = "default_checkpoint")]
    pub label: String,
}

fn default_checkpoint() -> String {
    "checkpoint".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SimPauseArgs {
    #[serde(default = "default_true")]
    pub paused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SimStepArgs {
    #[serde(default = "default_step")]
    pub seconds: f32,
}

fn default_step() -> f32 {
    1.0 / 60.0
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanStep {
    pub tool: String,
    #[serde(default)]
    pub args: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunPlanArgs {
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<PlanStep>>,
}

/// Emit JSON Schema for a core tool arg — smoke for schema parity.
pub fn observe_schema_json() -> String {
    let schema = schema_for!(ObserveArgs);
    serde_json::to_string_pretty(&schema).expect("schema serialize")
}

pub fn spawn_schema_json() -> String {
    let schema = schema_for!(SpawnArgs);
    serde_json::to_string_pretty(&schema).expect("schema serialize")
}

/// Tools implemented on the native `ToolRuntime` path.
pub const NATIVE_DONE: &[&str] = &[
    "ping",
    "observe",
    "spawn",
    "set_transform",
    "despawn",
    "clear",
    "world_hash",
    "undo_checkpoint",
    "undo",
    "undo_status",
    "sim_pause",
    "sim_resume",
    "sim_step",
    "bb_set",
    "bb_get",
    "bb_list",
    "list_catalog",
    "list_scenes",
    "load_scene",
    "scorecard",
    "benchmark", // helper for scorecard metrics; fill = entity registry
    "plan",      // offline regex compile (TS planGoal)
    "compose",   // offline intent parser
    "burst_spawn", // CPU transform fill; no GPU InstancedField
    "set_mood",
    "set_camera",
    "set_quality",
    "optimize",
    "run_plan", // explicit steps, or plan(goal) then execute
    "enable_physics",
    "impulse",
    "sim_stats",
    "pathfind",
    "path_follow",
    "flow_build",
    "flow_follow",
    "navmesh_path",
    "build_navmesh",
    "rebuild_nav",
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn observe_roundtrip() {
        let a = ObserveArgs {
            tag: Some("prop".into()),
            limit: 8,
            compact: true,
        };
        let v = serde_json::to_value(&a).unwrap();
        let b: ObserveArgs = serde_json::from_value(v).unwrap();
        assert!(b.compact);
        assert_eq!(b.limit, 8);
    }

    #[test]
    fn schemas_nonempty() {
        assert!(observe_schema_json().contains("ObserveArgs"));
        assert!(spawn_schema_json().contains("SpawnKind"));
    }

    #[test]
    fn dispatch_spawn_observe_hash_undo() {
        let mut rt = ToolRuntime::new();
        let sp = rt
            .call(
                "spawn",
                json!({ "kind": "monolith", "x": 1.0, "z": 2.0 }),
            )
            .unwrap();
        assert_eq!(sp["id"], 1);

        let obs = rt
            .call("observe", json!({ "compact": true, "limit": 8 }))
            .unwrap();
        assert_eq!(obs["n"], 1);
        assert_eq!(obs["objects"][0]["name"], "monolith");

        let h1 = rt.call("world_hash", json!({})).unwrap();
        rt.call("undo_checkpoint", json!({ "label": "pre" })).unwrap();
        rt.call(
            "set_transform",
            json!({ "id": 1, "x": 9.0 }),
        )
        .unwrap();
        let h2 = rt.call("world_hash", json!({})).unwrap();
        assert_ne!(h1["hash"], h2["hash"]);
        rt.call("undo", json!({})).unwrap();
        let h3 = rt.call("world_hash", json!({})).unwrap();
        assert_eq!(h1["hash"], h3["hash"]);
    }

    #[test]
    fn sim_clock_and_run_steps() {
        let mut rt = ToolRuntime::new();
        rt.call("sim_pause", json!({ "paused": true })).unwrap();
        let step = rt
            .call("sim_step", json!({ "seconds": 0.1 }))
            .unwrap();
        assert!((step["elapsed"].as_f64().unwrap() - 0.1).abs() < 1e-6);

        let results = rt
            .run_steps(&[
                PlanStep {
                    tool: "spawn".into(),
                    args: json!({ "kind": "orb", "y": 1.0 }),
                },
                PlanStep {
                    tool: "ping".into(),
                    args: json!({}),
                },
            ])
            .unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[1]["ok"], true);
    }

    #[test]
    fn catalog_scenes_scorecard() {
        let mut rt = ToolRuntime::new();
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert_eq!(cat["scope"], "aether-runtime-v0");
        assert!(cat["wins_at"].as_array().unwrap().len() >= 5);
        assert!(cat["loses_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "photoreal"));

        let scenes = rt.call("list_scenes", json!({})).unwrap();
        let names = scenes["scenes"].as_array().unwrap();
        assert!(names.iter().any(|v| v == "atrium"));
        assert!(names.iter().any(|v| v == "arena"));

        let loaded = rt
            .call("load_scene", json!({ "name": "atrium" }))
            .unwrap();
        assert_eq!(loaded["loaded"], true);
        assert_eq!(loaded["entities"], 5);
        let obs = rt.call("observe", json!({ "compact": true })).unwrap();
        assert_eq!(obs["n"], 5);
        assert_eq!(obs["scene"], "atrium");
        assert_eq!(obs["mood"], "dusk");

        let sc = rt.call("scorecard", json!({})).unwrap();
        assert!(sc["verdict"].as_str().unwrap().contains("Agent-native"));
        let photo = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "photoreal_rendering")
            .unwrap();
        assert!(photo["aether"].as_f64().unwrap() < 1.0);

        assert!(rt
            .call("load_scene", json!({ "name": "nope" }))
            .unwrap_err()
            .contains("unknown scene"));
    }

    #[test]
    fn plan_compose_burst_mood_camera_optimize() {
        let mut rt = ToolRuntime::new();
        let planned = rt
            .call("plan", json!({ "goal": "neon yard with cinematic camera" }))
            .unwrap();
        let tools: Vec<&str> = planned["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["tool"].as_str().unwrap())
            .collect();
        assert!(tools.contains(&"load_scene"));
        assert!(tools.contains(&"set_camera"));

        let run = rt
            .call(
                "run_plan",
                json!({ "goal": "neon yard with cinematic camera" }),
            )
            .unwrap();
        assert!(run["executed"].as_u64().unwrap() >= 3);
        assert_eq!(rt.world.scene, "neon_yard");

        let composed = rt
            .call("compose", json!({ "prompt": "12 golden monoliths" }))
            .unwrap();
        assert_eq!(composed["spawned"], 12);

        assert!(rt
            .call("compose", json!({ "prompt": "" }))
            .unwrap_err()
            .contains("prompt required"));

        let mood = rt
            .call("set_mood", json!({ "mood": "neon" }))
            .unwrap();
        assert_eq!(mood["mood"], "neon");
        assert!(rt
            .call("set_mood", json!({ "mood": "bogus" }))
            .unwrap_err()
            .contains("unknown mood"));

        let cam = rt
            .call(
                "set_camera",
                json!({ "x": 1.0, "y": 2.0, "z": 3.0, "yaw": 0.5, "pitch": -0.1 }),
            )
            .unwrap();
        assert_eq!(cam["x"], 1.0);

        let burst = rt
            .call("burst_spawn", json!({ "count": 500, "radius": 12 }))
            .unwrap();
        assert_eq!(burst["count"], 500);
        assert_eq!(burst["drawCalls"], 0);
        assert_eq!(rt.world.instances, 500);

        rt.call("set_quality", json!({ "tier": "fast" })).unwrap();
        let opt = rt.call("optimize", json!({})).unwrap();
        assert!(opt["tier"].is_string());
        assert_eq!(opt["culled_anims"], 0);
    }

    #[test]
    fn nav_and_physics_tools() {
        let mut rt = ToolRuntime::new();
        let sp = rt
            .call(
                "spawn",
                json!({ "kind": "drone", "x": -4.0, "y": 1.0, "z": -4.0 }),
            )
            .unwrap();
        let id = sp["id"].as_i64().unwrap() as i32;

        let rebuild = rt.call("rebuild_nav", json!({})).unwrap();
        assert_eq!(rebuild["navmesh_polys"], 16);
        let mesh = rt
            .call(
                "navmesh_path",
                json!({ "fx": -10.0, "fz": -10.0, "tx": 10.0, "tz": 10.0 }),
            )
            .unwrap();
        assert!(mesh["length"].as_u64().unwrap() >= 2);

        let pf = rt
            .call(
                "pathfind",
                json!({ "fx": -4.0, "fz": -4.0, "tx": 4.0, "tz": 4.0 }),
            )
            .unwrap();
        assert!(pf["length"].as_u64().unwrap() >= 2);

        let follow = rt
            .call(
                "path_follow",
                json!({ "id": id, "fx": -4.0, "fz": -4.0, "tx": 4.0, "tz": 4.0, "speed": 8.0 }),
            )
            .unwrap();
        assert_eq!(follow["ok"], true);

        let flow = rt
            .call("flow_build", json!({ "x": 2.0, "z": 2.0 }))
            .unwrap();
        assert_eq!(flow["ok"], true);
        let ff = rt
            .call("flow_follow", json!({ "ids": [id], "speed": 5.0 }))
            .unwrap();
        assert!(ff["following"].as_u64().unwrap() >= 1);

        rt.call("enable_physics", json!({ "id": id, "radius": 0.5 }))
            .unwrap();
        rt.call("impulse", json!({ "id": id, "y": 4.0, "x": 1.0 }))
            .unwrap();
        let step = rt
            .call("sim_step", json!({ "seconds": 0.05 }))
            .unwrap();
        assert!(step["physics"].as_u64().unwrap() >= 1);

        let stats = rt.call("sim_stats", json!({})).unwrap();
        assert_eq!(stats["physics_backend"], "soa_native");
        assert!(stats["soa_slots"].as_u64().unwrap() >= 1);

        let build = rt.call("build_navmesh", json!({})).unwrap();
        assert_eq!(build["polys"], 16);
    }
}
