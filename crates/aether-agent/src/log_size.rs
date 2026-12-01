//! Command-log size from the orb-rush eval.
//!
//! `command_log.size` becomes `{n}`. Tokens = ceil(JSON chars / 4).
//! Competitors are `steps_literature` times one `editor_play` payload.
//! Not the 45 FPS density stub.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn log_size() -> Value {
    json!({"n": recording()["command_log"]["size"].as_u64().unwrap_or(0)})
}

pub fn log_size_tokens() -> f64 {
    estimate_tokens(&log_size()) as f64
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
    fn recorded_log_size_beats_editor_steps() {
        assert_eq!(recording()["command_log"]["size"], 7);
        assert_eq!(recording()["command_log"]["seq"], 7);
        let tip = log_size();
        assert_eq!(tip["n"], 7);
        let tokens = log_size_tokens();
        assert!(tokens <= 4.0, "{tokens}");
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
