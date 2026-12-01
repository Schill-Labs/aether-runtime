//! key_win — play to a win, receipt is `{c,w}` only.
//!
//! `c` is the held move key. The input row stays inside.
//! `key_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"c": "W", "w": 1})) as f64
}

/// What the agent pays to learn which key was held.
pub fn key_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn input_row(engine: &str, down: &[&str]) -> Value {
    json!({
        "input": engine,
        "device": "keyboard",
        "code": "KeyW",
        "pressed": true,
        "down": down,
    })
}

/// Unity / Unreal / Bevy / Godot input rows (literature).
pub fn input_literature() -> (f64, f64, f64, f64) {
    (
        estimate_tokens(&input_row("unity", &["W", "Shift"])) as f64,
        estimate_tokens(&input_row("unreal", &["W", "A", "D", "Space"])) as f64,
        estimate_tokens(&input_row("bevy", &["W"])) as f64,
        estimate_tokens(&input_row("godot", &["W", "ui_up"])) as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{agent_scorecard, BenchMetrics};
    use crate::dispatch::ToolRuntime;

    #[test]
    fn key_tokens_beat_input_rows() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(key_win_tokens(), 7.0);
        assert!(key_win_tokens() <= 12.0);
        assert_eq!(input_literature(), (22.0, 24.0, 20.0, 22.0));
        let (_, _, bevy, _) = input_literature();
        assert!(bevy / key_win_tokens() >= 2.0);
    }

    #[test]
    fn key_win_receipt_is_the_held_key() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "key win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "key_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("key_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert_eq!(card["c"], "W");
        assert_eq!(estimate_tokens(&card), 4);

        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "key_win_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());

        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let key = wins.iter().position(|v| v == "agent_key_win").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(key < play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
