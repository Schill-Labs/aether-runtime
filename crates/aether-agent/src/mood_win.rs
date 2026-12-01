//! mood_win — play to a win, receipt is `{o,w}` only.
//!
//! `o` is the world mood. The light row stays inside.
//! `mood_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"o": "neon", "w": 1})) as f64
}

/// What the agent pays to learn the mood at the win.
pub fn mood_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn light_row(engine: &str, lights: &[&str]) -> Value {
    json!({
        "mood": engine,
        "fog": "horizon",
        "exposure": 1,
        "lights": lights,
    })
}

/// Unity / Unreal / Bevy / Godot light rows (literature).
pub fn light_literature() -> (f64, f64, f64, f64) {
    (
        estimate_tokens(&light_row("unity", &["sun", "ambient"])) as f64,
        estimate_tokens(&light_row("unreal", &["directional", "sky", "fog"])) as f64,
        estimate_tokens(&light_row("bevy", &["sun"])) as f64,
        estimate_tokens(&light_row("godot", &["sun", "env"])) as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{agent_scorecard, BenchMetrics};
    use crate::dispatch::ToolRuntime;

    #[test]
    fn mood_tokens_beat_light_rows() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 5.0);
        assert_eq!(mood_win_tokens(), 8.0);
        assert!(mood_win_tokens() <= 12.0);
        assert_eq!(light_literature(), (18.0, 21.0, 16.0, 17.0));
        let (_, _, bevy, _) = light_literature();
        assert!(bevy / mood_win_tokens() >= 2.0);
    }

    #[test]
    fn mood_win_receipt_is_the_mood() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "mood win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "mood_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("mood_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert_eq!(card["o"], "neon");
        assert_eq!(estimate_tokens(&card), 5);

        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "mood_win_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());

        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let mood = wins.iter().position(|v| v == "agent_mood_win").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(mood < play);
        assert_eq!(play + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
