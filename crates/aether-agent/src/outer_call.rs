//! Outer-call count from the orb-rush eval.
//!
//! `outer_calls` becomes `{c}`. Tokens = ceil(JSON chars / 4).
//! Competitors are `steps_literature` times one `editor_play` payload.
//! Not the 45 FPS density stub.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn outer_call() -> Value {
    json!({"c": recording()["outer_calls"].as_u64().unwrap_or(0)})
}

pub fn outer_call_tokens() -> f64 {
    estimate_tokens(&outer_call()) as f64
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
    fn recorded_outer_call_beats_editor_steps() {
        assert_eq!(recording()["outer_calls"], 1);
        assert_eq!(recording()["won"], true);
        let tip = outer_call();
        assert_eq!(tip["c"], 1);
        let tokens = outer_call_tokens();
        assert!(tokens <= 4.0, "{tokens}");
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
