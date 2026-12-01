//! Win bit from the orb-rush eval.
//!
//! `won: true` in `evals/recordings/orb-rush-full-game.json` becomes `{ok:1}`.
//! Tokens = ceil(JSON chars / 4). Competitors are `steps_literature` times
//! one `editor_play` payload. Not the 45 FPS density stub.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn win_bit() -> Value {
    json!({"ok": if recording()["won"].as_bool() == Some(true) { 1 } else { 0 }})
}

pub fn win_bit_tokens() -> f64 {
    estimate_tokens(&win_bit()) as f64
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
    fn recorded_win_bit_beats_editor_steps() {
        assert_eq!(recording()["won"], true);
        assert_eq!(win_bit(), json!({"ok": 1}));
        assert_eq!(win_bit_tokens(), 2.0);
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / win_bit_tokens() >= 2.0, "{name} {n}");
        }
    }
}
