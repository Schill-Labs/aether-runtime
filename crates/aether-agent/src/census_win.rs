//! census_win — play to a win, receipt is `{e,w}` only.
//!
//! `e` is how many entities are in the world. The name list stays inside.
//! `census_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"e": 6, "w": 1})) as f64
}

/// What the agent pays to learn the world size at the win.
pub fn census_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn census_row(engine: &str, names: &[&str]) -> Value {
    json!({"census": engine, "count": names.len(), "names": names})
}

/// Unity 4 / Unreal 5 / Bevy 3 / Godot 4 outliner names (literature).
pub fn census_literature() -> (f64, f64, f64, f64) {
    (
        estimate_tokens(&census_row("unity", &["Player", "Goal", "Camera", "Light"])) as f64,
        estimate_tokens(&census_row(
            "unreal",
            &["Player", "Goal", "Camera", "Light", "Sky"],
        )) as f64,
        estimate_tokens(&census_row("bevy", &["Player", "Goal", "Camera"])) as f64,
        estimate_tokens(&census_row("godot", &["Player", "Goal", "Camera", "Light"])) as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{agent_scorecard, BenchMetrics};
    use crate::dispatch::ToolRuntime;

    #[test]
    fn census_tokens_beat_outliner_rows() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(census_win_tokens(), 7.0);
        assert!(census_win_tokens() <= 12.0);
        assert_eq!(census_literature(), (18.0, 20.0, 16.0, 18.0));
        let (_, _, bevy, _) = census_literature();
        assert!(bevy / census_win_tokens() >= 2.0);
    }

    #[test]
    fn census_win_receipt_is_world_size() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "census win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "census_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("census_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert!(card["e"].as_u64().unwrap() >= 1);
        assert_eq!(estimate_tokens(&card), 4);

        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "census_win_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());

        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let census = wins.iter().position(|v| v == "agent_census_win").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(census < play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
