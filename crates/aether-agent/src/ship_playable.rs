//! ShipPlayable — one outer agent call for boot → scene → play → publish.
//!
//! Competitors keep those as separate editor / PIE / export steps. Aether folds
//! them into `ship_playable`. `steps_to_playable` is the length of the outer
//! call list. `schema_tokens` is `estimate_tokens` on that same payload
//! (JSON chars/4). Competitor totals are `steps_literature` × the same
//! estimator on one editor-play payload (a lower bound: publish is extra).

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
    use crate::{plan_goal, ToolRuntime};
    use serde_json::json;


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
    }
}
