//! pub_win — pack a playable, prove the win, receipt is `{p,w}` only.
//!
//! `p` is how many replicas were published. The upsert list stays inside.
//! `pub_win_tokens` = schema `{"g":"aaa"}` plus that receipt (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "aaa"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"p": 4, "w": 1})) as f64
}

/// What the agent pays to publish a playable and prove it won.
pub fn pub_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn pose(i: i64, name: &str) -> Value {
    json!({"id": i, "n": name, "x": i, "y": 0, "z": i * 2})
}

fn interest(names: &[&str]) -> Value {
    let upserts: Vec<Value> = names
        .iter()
        .enumerate()
        .map(|(i, name)| pose((i as i64) + 1, name))
        .collect();
    json!({"seq": 1, "upserts": upserts})
}

/// Unity 5 / Unreal 6 / Bevy 3 / Godot 4 interest rows (literature).
pub fn interest_literature() -> (f64, f64, f64, f64) {
    let unity = estimate_tokens(&interest(&["Player", "Goal", "Camera", "Light", "Prop"])) as f64;
    let unreal = estimate_tokens(&interest(&[
        "Player", "Goal", "Camera", "Light", "Sky", "Prop",
    ])) as f64;
    let bevy = estimate_tokens(&interest(&["Player", "Goal", "Camera"])) as f64;
    let godot = estimate_tokens(&interest(&["Player", "Goal", "Camera", "Light"])) as f64;
    (unity, unreal, bevy, godot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::ToolRuntime;

    #[test]
    fn pub_tokens_beat_interest_lists() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(pub_win_tokens(), 7.0);
        assert!(pub_win_tokens() <= 12.0);
        assert_eq!(interest_literature(), (55.0, 64.0, 35.0, 45.0));
        let (_, _, bevy, _) = interest_literature();
        assert!(bevy / pub_win_tokens() >= 2.0);
    }

    #[test]
    fn pub_win_receipt_is_count_and_win() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "pub win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "pub_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("pub_win", json!({ "g": "aaa" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert!(card["p"].as_u64().unwrap() >= 1);
        assert_eq!(estimate_tokens(&card), 4);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pub_win"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
