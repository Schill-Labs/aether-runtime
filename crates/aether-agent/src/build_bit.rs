//! Game-build beat flag from the orb-rush eval.
//!
//! `scorecard_agent_game_build_beats_all` becomes `{b:1}` when true.
//! Tokens = ceil(JSON chars / 4). Competitors are `steps_literature`
//! times one `editor_play` payload. Not the 45 FPS density stub.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn build_bit() -> Value {
    let bit = u64::from(recording()["scorecard_agent_game_build_beats_all"].as_bool().unwrap_or(false));
    json!({"b": bit})
}

pub fn build_bit_tokens() -> f64 {
    estimate_tokens(&build_bit()) as f64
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
    fn recorded_build_bit_beats_editor_steps() {
        assert_eq!(recording()["scorecard_agent_game_build_beats_all"], true);
        let tip = build_bit();
        assert_eq!(tip["b"], 1);
        let tokens = build_bit_tokens();
        assert!(tokens <= 4.0, "{tokens}");
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
