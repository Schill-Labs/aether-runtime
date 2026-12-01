//! Agent full-game-build eval — goal → run_plan/compose → verify → playable gates.
//! Run: `cargo test -p aether-agent --test eval_game_build`

use aether_agent::ToolRuntime;
use serde_json::json;

fn hash_of(rt: &mut ToolRuntime) -> String {
    rt.call("world_hash", json!({}))
        .unwrap()["hash"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn neon_arena_playable_loop() {
    let mut rt = ToolRuntime::new();

    let ping = rt.call("ping", json!({})).unwrap();
    assert_eq!(ping["ok"], true);

    let cat = rt.call("list_catalog", json!({})).unwrap();
    assert!(cat["wins_at"].as_array().unwrap().len() >= 5);

    let planned = rt
        .call("plan", json!({ "goal": "arena with cinematic camera" }))
        .unwrap();
    let tools: Vec<&str> = planned["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["tool"].as_str().unwrap())
        .collect();
    assert!(tools.contains(&"load_scene"));
    assert!(tools.contains(&"set_camera"));

    rt.call("undo_checkpoint", json!({ "label": "pre_build" }))
        .unwrap();

    let run = rt
        .call(
            "run_plan",
            json!({ "goal": "arena with cinematic camera" }),
        )
        .unwrap();
    assert!(run["executed"].as_u64().unwrap() >= 3);
    assert_eq!(rt.world.scene, "arena");

    let obs = rt
        .call("observe", json!({ "compact": true, "limit": 32 }))
        .unwrap();
    assert!(obs["n"].as_u64().unwrap() >= 6);
    assert_eq!(obs["scene"], "arena");

    let h0 = hash_of(&mut rt);
    rt.call("undo_checkpoint", json!({ "label": "pre_mutate" }))
        .unwrap();
    let id = obs["objects"][0]["id"].as_i64().unwrap();
    rt.call("set_transform", json!({ "id": id, "x": 99.0 }))
        .unwrap();
    let h1 = hash_of(&mut rt);
    assert_ne!(h0, h1, "world_hash must move on mutate");

    rt.call("undo", json!({})).unwrap();
    let h2 = hash_of(&mut rt);
    assert_eq!(h0, h2, "undo must restore world_hash");

    rt.call("sim_pause", json!({ "paused": true })).unwrap();
    let step = rt
        .call("sim_step", json!({ "seconds": 0.05 }))
        .unwrap();
    assert!((step["elapsed"].as_f64().unwrap() - 0.05).abs() < 1e-6);

    let key = rt
        .call("inject_key", json!({ "code": "KeyW", "down": true }))
        .unwrap();
    assert_eq!(key["code"], "KeyW");
    assert!(rt.injected_keys().contains("KeyW"));
    rt.call("inject_look", json!({ "dx": 12.0, "dy": -4.0 }))
        .unwrap();

    let sc = rt.call("scorecard", json!({})).unwrap();
    let verdict = sc["verdict"].as_str().unwrap();
    // #15 scorecard: honest "Still losing" / completion-bar verdict (not old Agent-native string).
    assert!(
        verdict.contains("Still losing") || verdict.contains("Completion bar met"),
        "unexpected verdict: {verdict}"
    );
}

#[test]
fn compose_yard_playable_loop() {
    let mut rt = ToolRuntime::new();
    rt.call("undo_checkpoint", json!({ "label": "empty" }))
        .unwrap();

    let run = rt
        .call(
            "run_plan",
            json!({ "goal": "8 golden monoliths with cinematic camera" }),
        )
        .unwrap();
    assert!(run["executed"].as_u64().unwrap() >= 2);

    let obs = rt
        .call("observe", json!({ "compact": true, "limit": 32 }))
        .unwrap();
    assert!(
        obs["n"].as_u64().unwrap() >= 8,
        "compose path must leave >=8 entities"
    );

    let h0 = hash_of(&mut rt);
    rt.call("undo_checkpoint", json!({ "label": "pre_clear" }))
        .unwrap();
    rt.call("clear", json!({ "all": true })).unwrap();
    assert_eq!(
        rt.call("observe", json!({ "compact": true })).unwrap()["n"],
        0
    );
    let h1 = hash_of(&mut rt);
    assert_ne!(h0, h1);

    rt.call("undo", json!({})).unwrap();
    let h2 = hash_of(&mut rt);
    assert_eq!(h0, h2);
}

#[test]
fn agent_demo_scene_loads() {
    let mut rt = ToolRuntime::new();
    let scenes = rt.call("list_scenes", json!({})).unwrap();
    assert!(scenes["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "agent_demo"));

    let loaded = rt
        .call("load_scene", json!({ "name": "agent_demo" }))
        .unwrap();
    assert_eq!(loaded["loaded"], true);
    assert_eq!(loaded["entities"], 6);
    assert_eq!(rt.world.scene, "agent_demo");
    assert_eq!(rt.world.mood, "neon");
}
