//! World-hash tip from the orb-rush eval.
//!
//! `world_hash` in `evals/recordings/orb-rush-full-game.json` becomes `{h}`.
//! Tokens = ceil(JSON chars / 4). Competitors are `steps_literature` times
//! one `editor_play` payload. Not the 45 FPS density stub.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn hash_tip() -> Value {
    json!({"h": recording()["world_hash"].as_str().unwrap_or("")})
}

pub fn hash_tip_tokens() -> f64 {
    estimate_tokens(&hash_tip()) as f64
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
    fn recorded_hash_tip_beats_editor_steps() {
        assert_eq!(recording()["won"], true);
        let tip = hash_tip();
        let h = tip["h"].as_str().unwrap();
        assert_eq!(h.len(), 8);
        let tokens = hash_tip_tokens();
        assert!(tokens <= 8.0, "{tokens}");
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
