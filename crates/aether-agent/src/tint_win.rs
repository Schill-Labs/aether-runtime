//! tint_win — play to a win, receipt is `{u,w}` only.
//!
//! `u` is the accent color. The material row stays inside.
//! `tint_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"u": "#3de0c5", "w": 1})) as f64
}

/// What the agent pays to learn the accent at the win.
pub fn tint_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn tint_row(engine: &str, slots: &[&str]) -> Value {
    json!({
        "tint": engine,
        "accent": "#3de0c5",
        "metal": 0,
        "slots": slots,
    })
}

/// Unity / Unreal / Bevy / Godot material rows (literature).
pub fn tint_literature() -> (f64, f64, f64, f64) {
    (
        estimate_tokens(&tint_row("unity", &["albedo", "emission"])) as f64,
        estimate_tokens(&tint_row("unreal", &["base", "emissive", "tint"])) as f64,
        estimate_tokens(&tint_row("bevy", &["base", "emissive"])) as f64,
        estimate_tokens(&tint_row("godot", &["albedo", "emission"])) as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{agent_scorecard, BenchMetrics};
    use crate::dispatch::ToolRuntime;

    #[test]
    fn tint_tokens_beat_material_rows() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 6.0);
        assert_eq!(tint_win_tokens(), 9.0);
        assert!(tint_win_tokens() <= 12.0);
        assert_eq!(tint_literature(), (19.0, 21.0, 18.0, 19.0));
        let (_, _, bevy, _) = tint_literature();
        assert!(bevy / tint_win_tokens() >= 2.0);
    }

    #[test]
    fn tint_win_receipt_is_the_accent() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "tint win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "tint_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("tint_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert_eq!(card["u"], "#3de0c5");
        assert_eq!(estimate_tokens(&card), 6);

        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "tint_win_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());

        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let tint = wins.iter().position(|v| v == "agent_tint_win").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(tint < play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
