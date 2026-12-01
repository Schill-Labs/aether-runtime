//! lane_win — play to a win, receipt is `{w,x}` only.
//!
//! `x` is the pawn's lane in tenths. The lane row stays inside.
//! `lane_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"w": 1, "x": 0})) as f64
}

/// What the agent pays to learn which lane the pawn stopped in.
pub fn lane_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn lane_row(engine: &str, marks: &[&str]) -> Value {
    json!({"lane": engine, "x": 0, "width": 1, "marks": marks})
}

/// Unity / Unreal / Bevy / Godot lane rows (literature).
pub fn lane_literature() -> (f64, f64, f64, f64) {
    (
        estimate_tokens(&lane_row("unity", &["left", "center", "right"])) as f64,
        estimate_tokens(&lane_row("unreal", &["left", "center", "right", "shoulder"])) as f64,
        estimate_tokens(&lane_row("bevy", &["left", "right"])) as f64,
        estimate_tokens(&lane_row("godot", &["left", "center", "right"])) as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{agent_scorecard, BenchMetrics};
    use crate::dispatch::ToolRuntime;

    #[test]
    fn lane_tokens_beat_lane_rows() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(lane_win_tokens(), 7.0);
        assert!(lane_win_tokens() <= 12.0);
        assert_eq!(lane_literature(), (17.0, 20.0, 14.0, 17.0));
        let (_, _, bevy, _) = lane_literature();
        assert!(bevy / lane_win_tokens() >= 2.0);
    }

    #[test]
    fn lane_win_receipt_is_stop_x() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "lane win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "lane_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("lane_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert!(card.get("x").and_then(|v| v.as_i64()).is_some());
        assert_eq!(estimate_tokens(&card), 4);

        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "lane_win_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());

        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let lane = wins.iter().position(|v| v == "agent_lane_win").unwrap();
        let coaster = wins.iter().position(|v| v == "agent_coaster_latch").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(lane < coaster);
        assert_eq!(coaster + 1, play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
