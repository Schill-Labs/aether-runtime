//! Game-build receipt taken from the checked-in eval recording.
//!
//! `evals/recordings/orb-rush-full-game.json` is the harness result
//! (`won`, `outer_calls`, `world_hash`). The receipt is those three
//! fields. Tokens = ceil(JSON chars / 4). Competitors are
//! `steps_literature` times one `editor_play` payload — a floor,
//! because each of their steps still returns its own log.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

/// `{c,h,w}` from the recording. Not the harness command_log.
pub fn receipt() -> Value {
    let row = recording();
    json!({
        "w": if row["won"].as_bool() == Some(true) { 1 } else { 0 },
        "h": row["world_hash"].as_str().unwrap_or(""),
        "c": row["outer_calls"].as_u64().unwrap_or(0),
    })
}

pub fn receipt_tokens() -> f64 {
    estimate_tokens(&receipt()) as f64
}

fn editor_play_tokens() -> f64 {
    estimate_tokens(&json!({"tool": "editor_play", "args": {"scene": "demo"}})) as f64
}

/// Unity / Unreal / Bevy / Godot: one editor-play payload per literature step.
pub fn literature() -> (f64, f64, f64, f64) {
    let per = editor_play_tokens();
    let (u, ue, b, g) = steps_literature();
    (u * per, ue * per, b * per, g * per)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_won_in_one_call_and_beats_godot() {
        let row = recording();
        assert_eq!(row["won"], true);
        assert_eq!(row["outer_calls"], 1);
        assert_eq!(row["loses_at_empty"], true);
        assert_eq!(row["invented_loop"][0], "plan_play");
        assert_eq!(receipt()["w"], 1);
        assert_eq!(receipt()["c"], 1);
        assert_eq!(receipt()["h"].as_str().unwrap().len(), 8);
        let tokens = receipt_tokens();
        assert!(tokens <= 16.0, "{tokens}");
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
