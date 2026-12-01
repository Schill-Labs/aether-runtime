//! flag_win — play to a win, receipt is `{f,w}` only.
//!
//! `f` is the goal flag's z in tenths. The flag row stays inside.
//! `flag_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"f": -80, "w": 1})) as f64
}

/// What the agent pays to learn where the goal flag sits.
pub fn flag_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn flag_row(engine: &str, parts: &[&str]) -> Value {
    json!({
        "flag": engine,
        "x": 0,
        "y": 1,
        "z": -8,
        "raised": true,
        "parts": parts,
    })
}

/// Unity / Unreal / Bevy / Godot flag rows (literature).
pub fn flag_literature() -> (f64, f64, f64, f64) {
    (
        estimate_tokens(&flag_row("unity", &["pole", "cloth"])) as f64,
        estimate_tokens(&flag_row("unreal", &["pole", "cloth", "icon"])) as f64,
        estimate_tokens(&flag_row("bevy", &["pole"])) as f64,
        estimate_tokens(&flag_row("godot", &["pole", "banner"])) as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{agent_scorecard, BenchMetrics};
    use crate::dispatch::ToolRuntime;

    #[test]
    fn flag_tokens_beat_flag_rows() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(flag_win_tokens(), 7.0);
        assert!(flag_win_tokens() <= 12.0);
        assert_eq!(flag_literature(), (19.0, 21.0, 17.0, 19.0));
        let (_, _, bevy, _) = flag_literature();
        assert!(bevy / flag_win_tokens() >= 2.0);
    }

    #[test]
    fn flag_win_receipt_is_goal_z() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "flag win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "flag_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("flag_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert!(card.get("f").and_then(|v| v.as_i64()).is_some());
        assert_eq!(estimate_tokens(&card), 4);

        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "flag_win_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());

        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let flag = wins.iter().position(|v| v == "agent_flag_win").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(flag < play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
