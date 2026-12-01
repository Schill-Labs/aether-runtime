//! spot_win — play to a win, receipt is `{w,z}` only.
//!
//! `z` is the pawn's stop position in tenths. The transform row stays inside.
//! `spot_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"w": 1, "z": -8})) as f64
}

/// What the agent pays to learn where the pawn stopped.
pub fn spot_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn spot_row(engine: &str, axes: &[&str]) -> Value {
    json!({"spot": engine, "x": 2, "y": 0, "z": -8, "axes": axes})
}

/// Unity / Unreal / Bevy / Godot position rows (literature).
pub fn spot_literature() -> (f64, f64, f64, f64) {
    (
        estimate_tokens(&spot_row("unity", &["Transform", "position"])) as f64,
        estimate_tokens(&spot_row("unreal", &["ActorLocation", "X", "Y", "Z"])) as f64,
        estimate_tokens(&spot_row("bevy", &["Transform"])) as f64,
        estimate_tokens(&spot_row("godot", &["position", "global"])) as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{agent_scorecard, BenchMetrics};
    use crate::dispatch::ToolRuntime;

    #[test]
    fn spot_tokens_beat_position_rows() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(spot_win_tokens(), 7.0);
        assert!(spot_win_tokens() <= 12.0);
        assert_eq!(spot_literature(), (17.0, 19.0, 14.0, 16.0));
        let (_, _, bevy, _) = spot_literature();
        assert!(bevy / spot_win_tokens() >= 2.0);
    }

    #[test]
    fn spot_win_receipt_is_stop_z() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "spot win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "spot_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("spot_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert!(card.get("z").and_then(|v| v.as_i64()).is_some());
        assert_eq!(estimate_tokens(&card), 4);

        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "spot_win_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());

        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let spot = wins.iter().position(|v| v == "agent_spot_win").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(spot < play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
