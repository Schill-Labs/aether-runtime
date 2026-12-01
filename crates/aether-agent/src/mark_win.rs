//! mark_win — play to a win, receipt is `{m,w}` only.
//!
//! `m` is the goal entity. The marker row stays inside.
//! `mark_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"m": 8, "w": 1})) as f64
}

/// What the agent pays to learn which goal was reached.
pub fn mark_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn mark_row(engine: &str, pins: &[&str]) -> Value {
    json!({
        "goal": engine,
        "id": 8,
        "name": "Goal",
        "tag": "goal",
        "x": 0,
        "z": -8,
        "pins": pins,
    })
}

/// Unity / Unreal / Bevy / Godot goal-marker rows (literature).
pub fn mark_literature() -> (f64, f64, f64, f64) {
    (
        estimate_tokens(&mark_row("unity", &["Waypoint", "Gizmo"])) as f64,
        estimate_tokens(&mark_row("unreal", &["TargetPoint", "Billboard", "Icon"])) as f64,
        estimate_tokens(&mark_row("bevy", &["Marker"])) as f64,
        estimate_tokens(&mark_row("godot", &["Marker3D", "gizmo"])) as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{agent_scorecard, BenchMetrics};
    use crate::dispatch::ToolRuntime;

    #[test]
    fn mark_tokens_beat_marker_rows() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(mark_win_tokens(), 7.0);
        assert!(mark_win_tokens() <= 12.0);
        assert_eq!(mark_literature(), (23.0, 27.0, 20.0, 23.0));
        let (_, _, bevy, _) = mark_literature();
        assert!(bevy / mark_win_tokens() >= 2.0);
    }

    #[test]
    fn mark_win_receipt_names_the_goal() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "mark win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "mark_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("mark_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert!(card["m"].as_i64().unwrap() > 0);
        assert_eq!(estimate_tokens(&card), 4);

        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "mark_win_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());

        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let mark = wins.iter().position(|v| v == "agent_mark_win").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(mark < play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
