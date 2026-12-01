//! aim_win — play to a win, receipt is `{a,w}` only.
//!
//! `a` is the aim heading in degrees. The rotation row stays inside.
//! `aim_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"a": 180, "w": 1})) as f64
}

/// What the agent pays to learn the heading that faced the goal.
pub fn aim_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn aim_row(engine: &str, extra: &[&str]) -> Value {
    json!({
        "aim": engine,
        "yaw": 1.25,
        "pitch": 0,
        "roll": 0,
        "extra": extra,
    })
}

/// Unity / Unreal / Bevy / Godot rotation rows (literature).
pub fn aim_literature() -> (f64, f64, f64, f64) {
    (
        estimate_tokens(&aim_row("unity", &["Transform", "Euler"])) as f64,
        estimate_tokens(&aim_row("unreal", &["ControlRotation", "Pitch", "Yaw"])) as f64,
        estimate_tokens(&aim_row("bevy", &["Transform"])) as f64,
        estimate_tokens(&aim_row("godot", &["rotation", "basis"])) as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{agent_scorecard, BenchMetrics};
    use crate::dispatch::ToolRuntime;

    #[test]
    fn aim_tokens_beat_rotation_rows() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(aim_win_tokens(), 7.0);
        assert!(aim_win_tokens() <= 12.0);
        assert_eq!(aim_literature(), (19.0, 22.0, 17.0, 19.0));
        let (_, _, bevy, _) = aim_literature();
        assert!(bevy / aim_win_tokens() >= 2.0);
    }

    #[test]
    fn aim_win_receipt_is_degrees() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "aim win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "aim_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("aim_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        let aim = card["a"].as_i64().unwrap();
        assert!((0..360).contains(&aim));
        assert_eq!(estimate_tokens(&card), 4);

        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "aim_win_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());

        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let aim_i = wins.iter().position(|v| v == "agent_aim_win").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(aim_i < play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
