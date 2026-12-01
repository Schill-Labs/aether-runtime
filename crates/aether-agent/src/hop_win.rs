//! hop_win — play to a win, receipt is `{h,w}` only.
//!
//! `h` is how many sim steps the win took. The hop list stays inside.
//! `hop_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"h": 2, "w": 1})) as f64
}

/// What the agent pays to learn how many sim steps the win took.
pub fn hop_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn hops(label: &str, names: &[&str]) -> Value {
    let steps: Vec<Value> = names
        .iter()
        .enumerate()
        .map(|(i, tool)| json!({"i": i + 1, "tool": tool}))
        .collect();
    json!({"hop": label, "steps": steps})
}

/// Unity 5 / Unreal 6 / Bevy 4 / Godot 5 hop rows (literature).
pub fn hop_literature() -> (f64, f64, f64, f64) {
    (
        estimate_tokens(&hops("unity", &["load", "possess", "sim", "sim", "check"])) as f64,
        estimate_tokens(&hops(
            "unreal",
            &["PIE", "possess", "tick", "tick", "tick", "check"],
        )) as f64,
        estimate_tokens(&hops("bevy", &["spawn", "aim", "sim", "check"])) as f64,
        estimate_tokens(&hops(
            "godot",
            &["scene", "possess", "drive", "sim", "check"],
        )) as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{agent_scorecard, BenchMetrics};
    use crate::dispatch::ToolRuntime;

    #[test]
    fn hop_tokens_beat_step_lists() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(hop_win_tokens(), 7.0);
        assert!(hop_win_tokens() <= 12.0);
        assert_eq!(hop_literature(), (35.0, 41.0, 28.0, 35.0));
        let (_, _, bevy, _) = hop_literature();
        assert!(bevy / hop_win_tokens() >= 2.0);
    }

    #[test]
    fn hop_win_receipt_counts_sim_steps() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "hop win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "hop_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("hop_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        let hops = card["h"].as_u64().unwrap();
        assert!(hops <= 4);
        assert_eq!(estimate_tokens(&card), 4);
        let log = rt.call("command_log", json!({ "limit": 32 })).unwrap();
        assert!(log["size"].as_u64().unwrap() >= 1);

        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "hop_win_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());

        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let hop = wins.iter().position(|v| v == "agent_hop_win").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(hop < play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
