//! lane_win — play to a win, receipt is `{w,x}` only.
//!
//! `x` is the stopped player x coordinate in tenths of a world unit.
//! `lane_win_tokens` estimates the JSON request and sample receipt.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

fn request_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"w": 1, "x": 0})) as f64
}

/// Estimated input plus sample receipt tokens.
pub fn lane_win_tokens() -> f64 {
    request_tokens() + reply_tokens()
}

fn lane_row(engine: &str, marks: &[&str]) -> Value {
    json!({"lane": engine, "x": 0, "width": 1, "marks": marks})
}

/// Modeled Unity / Unreal / Bevy / Godot lane rows passed to the same estimator.
pub fn modeled_lane_rows() -> (f64, f64, f64, f64) {
    (
        estimate_tokens(&lane_row("unity", &["left", "center", "right"])) as f64,
        estimate_tokens(&lane_row(
            "unreal",
            &["left", "center", "right", "shoulder"],
        )) as f64,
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
        assert_eq!(request_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(lane_win_tokens(), 7.0);
        assert!(lane_win_tokens() <= 12.0);
        assert_eq!(modeled_lane_rows(), (17.0, 20.0, 14.0, 17.0));
        let (_, _, bevy, _) = modeled_lane_rows();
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
        let stopped_x = rt.world.tagged("player").next().unwrap().x;
        assert_eq!(card["x"], (stopped_x * 10.0).round() as i64);
        assert_eq!(estimate_tokens(&card), 4);

        let run = rt.call("run_plan", json!({ "goal": "lane win" })).unwrap();
        assert_eq!(run["executed"], 1);
        assert_eq!(run["results"][0]["tool"], "lane_win");
        assert_eq!(run["results"][0]["result"], card);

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
        let coaster = wins
            .iter()
            .position(|v| v == "agent_coaster_latch")
            .unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(lane < coaster && coaster < play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
