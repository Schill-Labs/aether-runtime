//! World hash before the nav/physics run.
//!
//! `world_hash_before` becomes `{h}`. Tokens = ceil(JSON chars / 4).
//! Competitors are `steps_literature` times one `editor_play` payload.
//! Not the orb-rush tip hash and not the 45 FPS density stub.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/nav-physics-playable.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("nav recording")
}

pub fn hash_before() -> Value {
    json!({"h": recording()["world_hash_before"].as_str().unwrap_or("")})
}

pub fn hash_before_tokens() -> f64 {
    estimate_tokens(&hash_before()) as f64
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
    fn recorded_hash_before_beats_editor_steps() {
        let rec = recording();
        assert_eq!(rec["world_hash_before"], "f019fa00");
        assert_ne!(rec["world_hash_before"], rec["world_hash_after"]);
        let tip = hash_before();
        assert_eq!(tip["h"], "f019fa00");
        let tokens = hash_before_tokens();
        assert_eq!(tokens, 4.0);
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
