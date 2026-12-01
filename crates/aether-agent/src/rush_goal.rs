//! Goal string from the orb-rush eval.
//!
//! `goal` becomes `{g}`. Tokens = ceil(JSON chars / 4).
//! Competitors are `steps_literature` times one `editor_play` payload.
//! Not the 45 FPS density stub.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn rush_goal() -> Value {
    json!({"g": recording()["goal"].as_str().unwrap_or("")})
}

pub fn rush_goal_tokens() -> f64 {
    estimate_tokens(&rush_goal()) as f64
}

fn editor_play_tokens() -> f64 {
    estimate_tokens(&json!({"tool": "editor_play", "args": {"scene": "demo"}})) as f64
}

pub fn literature() -> (f64, f64, f64, f64) {
    let per = editor_play_tokens();
    let (u, ue, b, g) = steps_literature();
    (u * per, ue * per, b * per, g * per)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_rush_goal_beats_editor_steps() {
        let rec = recording();
        assert_eq!(rec["goal"], "orb rush playable full game");
        let tip = rush_goal();
        assert_eq!(tip["g"], "orb rush playable full game");
        let tokens = rush_goal_tokens();
        assert_eq!(tokens, 9.0);
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
