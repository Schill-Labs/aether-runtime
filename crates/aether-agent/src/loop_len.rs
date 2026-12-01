//! Invented-loop length from the orb-rush eval.
//!
//! `invented_loop` length becomes `{k}`. Tokens = ceil(JSON chars / 4).
//! Competitors are `steps_literature` times one `editor_play` payload.
//! Not the 45 FPS density stub.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn loop_len() -> Value {
    let n = recording()["invented_loop"].as_array().map(|a| a.len()).unwrap_or(0) as u64;
    json!({"k": n})
}

pub fn loop_len_tokens() -> f64 {
    estimate_tokens(&loop_len()) as f64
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
    fn recorded_loop_len_beats_editor_steps() {
        let rec = recording();
        let names = rec["invented_loop"].as_array().unwrap();
        assert_eq!(names.len(), 1);
        assert_eq!(names[0], "plan_play");
        let tip = loop_len();
        assert_eq!(tip["k"], 1);
        let tokens = loop_len_tokens();
        assert!(tokens <= 4.0, "{tokens}");
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
