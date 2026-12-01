//! grade_win — play to a win, receipt is `{q,w}` only.
//!
//! `q` is the render quality preset. The settings row stays inside.
//! `grade_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"q": "balanced", "w": 1})) as f64
}

/// What the agent pays to learn the quality preset at the win.
pub fn grade_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn grade_row(engine: &str, knobs: &[&str]) -> Value {
    json!({
        "grade": engine,
        "preset": "balanced",
        "scale": 1,
        "knobs": knobs,
    })
}

/// Unity / Unreal / Bevy / Godot quality rows (literature).
pub fn grade_literature() -> (f64, f64, f64, f64) {
    (
        estimate_tokens(&grade_row("unity", &["shadows", "msaa", "lod"])) as f64,
        estimate_tokens(&grade_row("unreal", &["shadows", "aa", "lumen"])) as f64,
        estimate_tokens(&grade_row("bevy", &["msaa", "shadows"])) as f64,
        estimate_tokens(&grade_row("godot", &["msaa", "shadows", "lod"])) as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{agent_scorecard, BenchMetrics};
    use crate::dispatch::ToolRuntime;

    #[test]
    fn grade_tokens_beat_settings_rows() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 6.0);
        assert_eq!(grade_win_tokens(), 9.0);
        assert!(grade_win_tokens() <= 12.0);
        assert_eq!(grade_literature(), (20.0, 21.0, 19.0, 20.0));
        let (_, _, bevy, _) = grade_literature();
        assert!(bevy / grade_win_tokens() >= 2.0);
    }

    #[test]
    fn grade_win_receipt_is_the_preset() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "grade win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "grade_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("grade_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert_eq!(card["q"], "balanced");
        assert_eq!(estimate_tokens(&card), 6);

        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "grade_win_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());

        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let grade = wins.iter().position(|v| v == "agent_grade_win").unwrap();
        let pitcher = wins.iter().position(|v| v == "agent_pitcher_latch").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(grade < pitcher);
        assert_eq!(pitcher + 1, play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
