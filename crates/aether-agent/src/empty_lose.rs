//! Empty-loss flag from the orb-rush eval.
//!
//! `loses_at_empty` becomes `{e:1}` when true. Tokens = ceil(JSON chars / 4).
//! Competitors are `steps_literature` times one `editor_play` payload.
//! Not the 45 FPS density stub.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn empty_lose() -> Value {
    let bit = u64::from(recording()["loses_at_empty"].as_bool().unwrap_or(false));
    json!({"e": bit})
}

pub fn empty_lose_tokens() -> f64 {
    estimate_tokens(&empty_lose()) as f64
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
    fn recorded_empty_lose_beats_editor_steps() {
        assert_eq!(recording()["loses_at_empty"], true);
        let tip = empty_lose();
        assert_eq!(tip["e"], 1);
        let tokens = empty_lose_tokens();
        assert!(tokens <= 4.0, "{tokens}");
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
