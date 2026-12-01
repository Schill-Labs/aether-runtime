//! id_win — play to a win, receipt is `{i,w}` only.
//!
//! `i` is the pawn that won. The inspector row stays inside.
//! `id_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"i": 4, "w": 1})) as f64
}

/// What the agent pays to learn which pawn won.
pub fn id_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn ident(engine: &str, extra: &[&str]) -> Value {
    json!({
        "engine": engine,
        "id": 4,
        "name": "Player",
        "tag": "player",
        "mode": "character",
        "x": 0,
        "y": 0,
        "z": 10,
        "yaw": 0,
        "extra": extra,
    })
}

/// Unity / Unreal / Bevy / Godot inspector identity rows (literature).
pub fn ident_literature() -> (f64, f64, f64, f64) {
    let unity = estimate_tokens(&ident("unity", &["Transform", "Tag", "InstanceID"])) as f64;
    let unreal = estimate_tokens(&ident("unreal", &["Actor", "Tags", "UniqueID", "PIE"])) as f64;
    let bevy = estimate_tokens(&ident("bevy", &["Entity", "Name"])) as f64;
    let godot = estimate_tokens(&ident("godot", &["Node", "groups", "remote"])) as f64;
    (unity, unreal, bevy, godot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::ToolRuntime;

    #[test]
    fn id_tokens_beat_inspector_rows() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(id_win_tokens(), 7.0);
        assert!(id_win_tokens() <= 12.0);
        assert_eq!(ident_literature(), (36.0, 37.0, 32.0, 35.0));
        let (_, _, bevy, _) = ident_literature();
        assert!(bevy / id_win_tokens() >= 2.0);
    }

    #[test]
    fn id_win_receipt_names_the_pawn() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "id win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "id_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("id_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert!(card["i"].as_i64().unwrap() > 0);
        assert_eq!(estimate_tokens(&card), 4);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let id = wins.iter().position(|v| v == "agent_id_win").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(id < play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let sc = crate::catalog::agent_scorecard(crate::catalog::BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "id_win_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());
    }
}
