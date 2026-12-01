//! dist_win — play to a win, receipt is `{d,w}` only.
//!
//! `d` is the goal distance in tenths. The check_goal row stays inside.
//! `dist_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"d": 0, "w": 1})) as f64
}

/// What the agent pays to learn the win and the distance.
pub fn dist_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn goal_row(engine: &str, watch: &[&str]) -> Value {
    json!({
        "won": true,
        "distance": 1.25,
        "radius": 2.5,
        "player": "Player",
        "goal": "Goal",
        "engine": engine,
        "watch": watch,
    })
}

/// Unity / Unreal / Bevy / Godot goal-check rows (literature).
pub fn row_literature() -> (f64, f64, f64, f64) {
    let unity = estimate_tokens(&goal_row("unity", &["Transform", "Debug.Log", "Assert"])) as f64;
    let unreal = estimate_tokens(&goal_row("unreal", &["GetDistanceTo", "PrintString", "PIE"])) as f64;
    let bevy = estimate_tokens(&goal_row("bevy", &["Transform", "info"])) as f64;
    let godot = estimate_tokens(&goal_row("godot", &["distance_to", "print", "remote"])) as f64;
    (unity, unreal, bevy, godot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::ToolRuntime;

    #[test]
    fn dist_tokens_beat_goal_rows() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(dist_win_tokens(), 7.0);
        assert!(dist_win_tokens() <= 12.0);
        assert_eq!(row_literature(), (34.0, 35.0, 30.0, 33.0));
        let (_, _, bevy, _) = row_literature();
        assert!(bevy / dist_win_tokens() >= 2.0);
    }

    #[test]
    fn dist_win_receipt_is_tenths() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "dist win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "dist_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("dist_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert!(card["d"].as_i64().unwrap() <= 25);
        assert_eq!(estimate_tokens(&card), 4);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dist_win"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
