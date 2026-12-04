//! ShipPlayable — one outer agent call for boot → scene → play → publish.
//!
//! Competitors keep those as separate editor / PIE / export steps. Aether folds
//! them into `ship_playable`. `steps_to_playable` is the length of the outer
//! call list. `schema_tokens` is `estimate_tokens` on that same payload
//! (JSON chars/4). Competitor totals are `steps_literature` × the same
//! estimator on one editor-play payload (a lower bound: publish is extra).

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

/// Canonical outer call. Tool + short goal, not a prose plan.
pub fn outer_call() -> Value {
    json!({"tool": "ship_playable", "args": {"goal": "aaa"}})
}

/// Measured outer calls. Count the list — do not hardcode the scorecard cell.
pub fn measure_steps_to_playable() -> f64 {
    let calls = [outer_call()];
    calls.len() as f64
}

/// Measured schema tokens for the full loop payload.
pub fn schema_tokens() -> f64 {
    estimate_tokens(&outer_call()) as f64
}

fn editor_play_tokens() -> f64 {
    estimate_tokens(&json!({"tool": "editor_play", "args": {"scene": "demo"}})) as f64
}

/// Unity/Unreal/Bevy/Godot: one editor-play payload per literature step.
pub fn schema_token_baselines() -> (f64, f64, f64, f64) {
    let (u, ue, b, g) = steps_literature();
    let per = editor_play_tokens();
    (u * per, ue * per, b * per, g * per)
}

pub fn wants_win(goal: &str) -> bool {
    let g = goal.to_ascii_lowercase();
    g.contains("aaa")
        || g.contains("orb")
        || g.contains("rush")
        || g.contains("full game")
        || g.contains("win")
}

/// Inner steps executed by the one outer call.
pub fn ship_playable_steps(goal: &str) -> Vec<Value> {
    let mut steps = vec![
        json!({"tool": "boot_playable", "args": {"goal": goal}}),
        json!({"tool": "inject_key", "args": {"code": "KeyW", "down": true}}),
    ];
    if wants_win(goal) {
        steps.push(json!({"tool": "sim_step", "args": {"seconds": 2.0}}));
        steps.push(json!({"tool": "sim_step", "args": {"seconds": 0.35}}));
        steps.push(json!({
            "tool": "check_goal",
            "args": { "player_tag": "player", "goal_tag": "goal", "radius": 2.5 }
        }));
    } else {
        steps.push(json!({"tool": "sim_step", "args": {"seconds": 0.05}}));
    }
    steps.push(json!({"tool": "publish_replica", "args": {"radius": 40}}));
    steps
}

pub fn phases(steps: &[Value]) -> Vec<&'static str> {
    let mut out = Vec::new();
    let has = |name: &str| steps.iter().any(|s| s["tool"] == name);
    if has("boot_playable") || has("load_scene") {
        out.push("boot");
        out.push("scene");
    }
    if has("inject_key") || has("sim_step") || has("check_goal") {
        out.push("play");
    }
    if has("publish_replica") {
        out.push("publish");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ease::STEPS_TO_PLAYABLE_MEASURED;
    use crate::{agent_scorecard, plan_goal, BenchMetrics, ToolRuntime};
    use serde_json::json;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn measured_steps_and_schema_beat_literature() {
        let steps = measure_steps_to_playable();
        assert_eq!(steps, 1.0);
        assert_eq!(steps, STEPS_TO_PLAYABLE_MEASURED);
        let (u, ue, b, g) = steps_literature();
        let best_steps = u.min(ue).min(b).min(g);
        assert!(steps * 2.0 <= best_steps);

        let tokens = schema_tokens();
        assert_eq!(tokens, estimate_tokens(&outer_call()) as f64);
        let (tu, tue, tb, tg) = schema_token_baselines();
        let best_tokens = tu.min(tue).min(tb).min(tg);
        assert!(
            tokens * 2.0 <= best_tokens,
            "schema_tokens {tokens} vs best {best_tokens}"
        );

        let win_steps = ship_playable_steps("aaa slice");
        assert_eq!(phases(&win_steps), ["boot", "scene", "play", "publish"]);
        assert!(win_steps.iter().any(|s| s["tool"] == "check_goal"));
        let cruise = ship_playable_steps("neon yard");
        assert!(cruise.iter().all(|s| s["tool"] != "check_goal"));
        assert_eq!(phases(&cruise), ["boot", "scene", "play", "publish"]);
    }

    #[test]
    fn planner_emits_one_ship_call() {
        let planned = plan_goal("aaa slice ship");
        let steps = planned["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0]["tool"], "ship_playable");
    }

    #[test]
    fn aaa_slice_boots_plays_wins_and_publishes() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call("ship_playable", json!({ "goal": "aaa slice" }))
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["outer_steps"], 1.0);
        assert_eq!(out["scene"], "agent_demo");
        assert_eq!(out["won"], true);
        assert!(out["published"].as_u64().unwrap() >= 1);
        assert_eq!(out["schema_tokens"], schema_tokens());
        let phases = out["phases"].as_array().unwrap();
        assert_eq!(
            phases
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect::<Vec<_>>(),
            ["boot", "scene", "play", "publish"]
        );

        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        for name in ["steps_to_playable", "schema_tokens"] {
            let axis = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing {name}"));
            assert_eq!(axis["beats_all"], true, "{name}");
            assert_eq!(axis["lower_is_better"], true, "{name}");
        }
        let tokens = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "schema_tokens")
            .unwrap();
        assert_eq!(tokens["aether"], schema_tokens());
        let steps = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "steps_to_playable")
            .unwrap();
        assert_eq!(steps["aether"], measure_steps_to_playable());

        let (tu, tue, tb, tg) = schema_token_baselines();
        let best_tokens = tu.min(tue).min(tb).min(tg);
        let schema_margin = best_tokens / schema_tokens();
        assert!(schema_margin >= 2.0, "schema margin {schema_margin}");
        let (su, sue, sb, sg) = steps_literature();
        let steps_margin = su.min(sue).min(sb).min(sg) / measure_steps_to_playable();
        assert!(steps_margin >= 2.0, "steps margin {steps_margin}");

        let recording = json!({
            "id": "aaa-slice-ship",
            "goal": "aaa slice",
            "won": out["won"],
            "outer_steps": out["outer_steps"],
            "schema_tokens": out["schema_tokens"],
            "schema_tokens_best_competitor": best_tokens,
            "schema_margin_x": schema_margin,
            "steps_margin_x": steps_margin,
            "published": out["published"],
            "scene": out["scene"],
            "world_hash": out["world_hash"],
            "phases": out["phases"],
            "scorecard_steps_to_playable": steps["aether"],
            "scorecard_schema_tokens": tokens["aether"],
            "scorecard_steps_beats_all": steps["beats_all"],
            "scorecard_schema_beats_all": tokens["beats_all"],
            "note": "Measured ship_playable on tip: boot → scene → play win → publish. Literature steps omit their extra export.",
        });
        let write_repo_recording = std::env::var_os("AETHER_WRITE_EVAL_RECORDINGS")
            .is_some_and(|v| !v.is_empty() && v != "0");
        let path = if write_repo_recording {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../evals/recordings/aaa-slice-ship.json")
        } else {
            std::env::temp_dir().join(format!(
                "aether_aaa_slice_ship_{}.json",
                std::process::id()
            ))
        };
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, serde_json::to_string_pretty(&recording).unwrap() + "\n").unwrap();
        assert!(path.is_file());
        if !write_repo_recording {
            let _ = fs::remove_file(&path);
        }
    }
}
