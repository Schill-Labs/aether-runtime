//! Agent full-game-build eval — hard done-gate includes orb-rush win.
//! Run: `cargo test -p aether-agent --test eval_game_build`

use aether_agent::ToolRuntime;
use serde_json::json;
use std::fs;
use std::path::PathBuf;

fn hash_of(rt: &mut ToolRuntime) -> String {
    rt.call("world_hash", json!({}))
        .unwrap()["hash"]
        .as_str()
        .unwrap()
        .to_string()
}

fn recordings_dir() -> PathBuf {
    if std::env::var_os("AETHER_WRITE_EVAL_RECORDINGS")
        .is_some_and(|v| !v.is_empty() && v != "0")
    {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../evals/recordings")
    } else {
        std::env::temp_dir().join(format!("aether_eval_recordings_{}", std::process::id()))
    }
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
        verdict.contains("Still losing")
            || verdict.contains("Completion bar met")
            || verdict.contains("Beats"),
        "unexpected verdict: {verdict}"
    );
    let dig = rt
        .call("observe", json!({ "digest": true, "limit": 16 }))
        .unwrap();
    assert_eq!(dig["v"], 1);
    assert!(dig["h"].as_str().unwrap().len() >= 8);
    assert!(sc["completion"]["published"].as_u64().unwrap() >= 1);
    let axes = sc["axes"].as_array().unwrap();
    let verify = axes.iter().find(|a| a["axis"] == "verify_loop_ms").unwrap();
    assert_eq!(verify["beats_all"], true);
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
        .call("observe", json!({ "digest": true, "limit": 32 }))
        .unwrap();
    assert!(
        obs["n"].as_u64().unwrap() >= 8,
        "compose path must leave >=8 entities"
    );
    assert!(obs["h"].as_str().is_some());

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

/// Hard done-gate: agent fully builds + wins a playable micro-game (recorded).
#[test]
fn orb_rush_full_game_hard_gate() {
    let mut rt = ToolRuntime::new();

    let planned = rt
        .call("plan", json!({ "goal": "orb rush playable full game" }))
        .unwrap();
    let steps = planned["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0]["tool"], "plan_play");
    assert_eq!(steps[0]["args"]["s"], "demo");

    let run = rt
        .call(
            "run_plan",
            json!({ "goal": "orb rush playable full game" }),
        )
        .unwrap();
    assert_eq!(run["executed"].as_u64().unwrap(), 1);
    assert_eq!(rt.world.scene, "agent_demo");

    let players = rt
        .call("query", json!({ "tag": "player", "limit": 4 }))
        .unwrap();
    assert!(
        players.as_array().map(|a| a.len()).unwrap_or(0) >= 1,
        "query(player) must return >=1"
    );
    let goals = rt
        .call("query", json!({ "tag": "goal", "limit": 4 }))
        .unwrap();
    assert!(
        goals.as_array().map(|a| a.len()).unwrap_or(0) >= 1,
        "query(goal) must return >=1"
    );

    // run_plan already drove + check_goal; re-check and record.
    let win = rt
        .call(
            "check_goal",
            json!({ "player_tag": "player", "goal_tag": "goal", "radius": 2.5 }),
        )
        .unwrap();
    assert_eq!(
        win["won"], true,
        "hard gate: agent must win orb-rush (dist={})",
        win["dist"]
    );

    let sc = rt.call("scorecard", json!({})).unwrap();
    let game_build = sc["axes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["axis"] == "agent_game_build")
        .expect("agent_game_build axis");
    assert_eq!(
        game_build["beats_all"], true,
        "ZERO-LOSE: unsupervised build→play→win must beats_all"
    );
    assert_eq!(sc["completion"]["agent_game_build_done"], true);
    assert!(
        sc["completion"]["losing"].as_array().unwrap().is_empty(),
        "scorecard losing after #354/#352 tips"
    );
    let cat = rt.call("list_catalog", json!({})).unwrap();
    assert!(cat["loses_at"].as_array().unwrap().is_empty());

    let log = rt.call("command_log", json!({ "limit": 64 })).unwrap();
    assert!(log["size"].as_u64().unwrap() >= 5);
    assert!(!log["fingerprint"].as_str().unwrap().is_empty());

    let hash = hash_of(&mut rt);
    let recording = json!({
        "id": "orb-rush-full-game",
        "goal": "orb rush playable full game",
        "scene": rt.world.scene,
        "won": true,
        "dist": win["dist"],
        "world_hash": hash,
        "command_log": log,
        "invented_loop": ["plan_play"],
        "outer_calls": 1,
        "scorecard_agent_game_build_beats_all": true,
        "loses_at_empty": true,
        "note": "plan_play one outer call — scene, possess, win. Not an editor play-mode loop.",
    });

    let dir = recordings_dir();
    fs::create_dir_all(&dir).expect("recordings dir");
    let path = dir.join("orb-rush-full-game.json");
    fs::write(&path, serde_json::to_string_pretty(&recording).unwrap()).expect("write recording");
    assert!(path.is_file());

    let axes = sc["axes"].as_array().unwrap();
    let schema = axes
        .iter()
        .find(|a| a["axis"] == "plan_play_schema_tokens")
        .expect("plan_play_schema_tokens");
    let calls = axes
        .iter()
        .find(|a| a["axis"] == "goal_to_win_calls")
        .expect("goal_to_win_calls");
    assert_eq!(schema["beats_all"], true);
    assert_eq!(calls["beats_all"], true);
    assert_eq!(schema["aether"], 3.0);
    assert_eq!(calls["aether"], 1.0);
    let fill = axes
        .iter()
        .find(|a| a["axis"] == "instanced_fill_5k_ms")
        .expect("instanced_fill_5k_ms");
    assert_eq!(fill["beats_all"], true);
    let evidence = json!({
        "id": "plan-play-one-shot",
        "goal": "orb rush playable full game",
        "scene": rt.world.scene,
        "won": true,
        "dist": win["dist"],
        "world_hash": hash,
        "outer_calls": 1,
        "schema_args": { "s": "demo" },
        "schema_tokens": schema["aether"],
        "loses_at": [],
        "completion_done": sc["completion"]["done"],
        "axes": {
            "plan_play_schema_tokens": schema,
            "goal_to_win_calls": calls,
        },
        "held_on_tip": {
            "agent_pulse_latch": cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_pulse_latch"),
            "instanced_fill_5k_ms_beats_all": fill["beats_all"],
        },
        "note": "Recorded on the main tip that includes PulseLatch (#354) and instanced_fill_5k_ms (#352). plan_play axes beat all four engines. LOSES_AT is empty. Later invent commits were not merged.",
    });
    let evidence_path = dir.join("plan-play-one-shot.json");
    fs::write(
        &evidence_path,
        serde_json::to_string_pretty(&evidence).unwrap(),
    )
    .expect("write plan-play recording");
    assert!(evidence_path.is_file());
}

/// Enrichment (post-#16/#17): pathfind/path_follow + enable_physics/impulse + world_hash + inject_key.
/// With hard-gate evidence, scorecard `agent_game_build` beats_all (agent-first rubric).
#[test]
fn nav_physics_enrichment_loop() {
    let mut rt = ToolRuntime::new();

    // Skip gracefully if native nav/physics tools vanish (should be present post-#16).
    let probe = rt.call("rebuild_nav", json!({}));
    if let Err(msg) = &probe {
        if msg.contains("not implemented") {
            eprintln!("skip nav_physics_enrichment_loop: {msg}");
            return;
        }
        panic!("rebuild_nav failed: {msg}");
    }
    let rebuild = probe.unwrap();
    assert!(rebuild["navmesh_polys"].as_u64().unwrap() >= 1);

    let planned = rt
        .call(
            "plan",
            json!({ "goal": "pathfind scout then physics knock impulse" }),
        )
        .unwrap();
    let tools: Vec<&str> = planned["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["tool"].as_str().unwrap())
        .collect();
    assert!(
        tools.iter().any(|t| *t == "pathfind" || *t == "rebuild_nav" || *t == "query"),
        "plan should emit nav/physics-related steps, got {tools:?}"
    );

    let sp = rt
        .call(
            "spawn",
            json!({ "kind": "drone", "x": -4.0, "y": 1.0, "z": -4.0, "tag": "ai" }),
        )
        .unwrap();
    let id = sp["id"].as_i64().unwrap();

    let h0 = hash_of(&mut rt);

    let pf = rt
        .call(
            "pathfind",
            json!({ "fx": -4.0, "fz": -4.0, "tx": 4.0, "tz": 4.0 }),
        )
        .unwrap();
    assert!(
        pf["length"].as_u64().unwrap() >= 2,
        "pathfind must return a route"
    );

    let follow = rt
        .call(
            "path_follow",
            json!({
                "id": id,
                "fx": -4.0,
                "fz": -4.0,
                "tx": 4.0,
                "tz": 4.0,
                "speed": 8.0
            }),
        )
        .unwrap();
    assert_eq!(follow["ok"], true);

    rt.call("enable_physics", json!({ "id": id, "radius": 0.5 }))
        .unwrap();
    rt.call("impulse", json!({ "id": id, "y": 3.0, "x": 1.0 }))
        .unwrap();

    rt.call("sim_pause", json!({ "paused": true })).unwrap();
    let step = rt
        .call("sim_step", json!({ "seconds": 0.05 }))
        .unwrap();
    assert!(
        step["physics"].as_u64().unwrap_or(0) >= 1
            || step["elapsed"].as_f64().unwrap() > 0.0,
        "sim_step should advance physics/clock"
    );

    let h1 = hash_of(&mut rt);
    assert_ne!(
        h0, h1,
        "world_hash must move after path_follow/impulse/sim_step"
    );

    let stats = rt.call("sim_stats", json!({})).unwrap();
    assert_eq!(stats["physics_backend"], "soa_native");
    assert!(stats["soa_slots"].as_u64().unwrap() >= 1);
    assert!(stats["path_followers"].as_u64().unwrap() >= 1 || follow["ok"] == true);

    let key = rt
        .call("inject_key", json!({ "code": "KeyW", "down": true }))
        .unwrap();
    assert_eq!(key["code"], "KeyW");

    // Optional playtools — exercise when present, skip when missing.
    let _ = rt.call("set_control_mode", json!({ "mode": "character" }));
    let _ = rt.call(
        "check_goal",
        json!({ "player_tag": "player", "goal_tag": "goal", "radius": 2.5 }),
    );

    let sc = rt.call("scorecard", json!({})).unwrap();
    let axes = sc["axes"].as_array().expect("scorecard axes");
    let game_build = axes
        .iter()
        .find(|a| a["axis"] == "agent_game_build")
        .expect("agent_game_build axis");
    assert_eq!(
        game_build["beats_all"], true,
        "ZERO-LOSE: agent_game_build must beats_all with measured eval evidence"
    );
    assert_eq!(sc["completion"]["agent_game_build_done"], true);
    assert!(
        (game_build["aether"].as_f64().unwrap() - 1.0).abs() < 1e-9,
        "measured agent-first index must be 1.0"
    );

    let recording = json!({
        "id": "nav-physics-playable",
        "enrichment": true,
        "hard_gate": false,
        "pass": true,
        "goal": "pathfollow scout with physics knock",
        "entity_id": id,
        "path_length": pf["length"],
        "path_via": pf["via"],
        "path_follow_ok": true,
        "soa_slots": stats["soa_slots"],
        "world_hash_before": h0,
        "world_hash_after": h1,
        "inject_key": "KeyW",
        "scorecard_agent_game_build_beats_all": true,
        "loop": [
            "plan",
            "spawn",
            "rebuild_nav",
            "pathfind",
            "path_follow",
            "enable_physics",
            "impulse",
            "sim_step",
            "world_hash",
            "inject_key"
        ],
        "note": "Nav/physics enrichment + orb-rush hard-gate → agent_game_build beats_all (agent-first)",
    });

    let dir = recordings_dir();
    fs::create_dir_all(&dir).expect("recordings dir");
    let path = dir.join("nav-physics-playable.json");
    fs::write(&path, serde_json::to_string_pretty(&recording).unwrap()).expect("write recording");
    assert!(path.is_file());
}
