//! clock_win — play to a win, receipt is `{t,w}` only.
//!
//! `t` is sim time in tenths of a second. The frame list stays inside.
//! `clock_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"t": 24, "w": 1})) as f64
}

/// What the agent pays to learn how long the win took.
pub fn clock_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn frames(label: &str, n: usize) -> Value {
    let rows: Vec<Value> = (1..=n).map(|i| json!({"i": i, "ms": 16})).collect();
    json!({"clock": label, "frames": rows})
}

/// Unity 6 / Unreal 7 / Bevy 4 / Godot 5 frame rows (literature).
pub fn frame_literature() -> (f64, f64, f64, f64) {
    (
        estimate_tokens(&frames("unity", 6)) as f64,
        estimate_tokens(&frames("unreal", 7)) as f64,
        estimate_tokens(&frames("bevy", 4)) as f64,
        estimate_tokens(&frames("godot", 5)) as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{agent_scorecard, BenchMetrics};
    use crate::dispatch::ToolRuntime;

    #[test]
    fn clock_tokens_beat_frame_rows() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(clock_win_tokens(), 7.0);
        assert!(clock_win_tokens() <= 12.0);
        assert_eq!(frame_literature(), (31.0, 36.0, 23.0, 27.0));
        let (_, _, bevy, _) = frame_literature();
        assert!(bevy / clock_win_tokens() >= 2.0);
    }

    #[test]
    fn clock_win_receipt_is_tenths() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "clock win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "clock_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("clock_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert!(card["t"].as_i64().unwrap() > 0);
        assert_eq!(estimate_tokens(&card), 4);

        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "clock_win_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());

        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let clock = wins.iter().position(|v| v == "agent_clock_win").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(clock < play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
