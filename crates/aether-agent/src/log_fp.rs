//! Command-log fingerprint from the orb-rush eval.
//!
//! `command_log.fingerprint` becomes `{f}`. Tokens = ceil(JSON chars / 4).
//! Competitors are `steps_literature` times one `editor_play` payload.
//! Not the 45 FPS density stub.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn log_fp() -> Value {
    let rec = recording();
    json!({"f": rec["command_log"]["fingerprint"].as_str().unwrap_or("")})
}

pub fn log_fp_tokens() -> f64 {
    estimate_tokens(&log_fp()) as f64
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
    fn recorded_log_fp_beats_editor_steps() {
        let rec = recording();
        let fp = rec["command_log"]["fingerprint"].as_str().unwrap();
        assert!(fp.contains("7:list_catalog:1"), "{fp}");
        let tip = log_fp();
        assert_eq!(tip["f"], fp);
        let tokens = log_fp_tokens();
        assert_eq!(tokens, 24.0);
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
