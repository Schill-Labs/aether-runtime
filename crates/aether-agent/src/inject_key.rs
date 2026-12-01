//! Injected key from the nav/physics eval.
//!
//! `inject_key` becomes `{k}`. Tokens = ceil(JSON chars / 4).
//! Competitors are `steps_literature` times one `editor_play` payload.
//! Not the 45 FPS density stub. `command_log.seq` is the same 7 as size.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/nav-physics-playable.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("nav recording")
}

pub fn inject_key() -> Value {
    json!({"k": recording()["inject_key"].as_str().unwrap_or("")})
}

pub fn inject_key_tokens() -> f64 {
    estimate_tokens(&inject_key()) as f64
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
    fn recorded_inject_key_beats_editor_steps() {
        let rec = recording();
        assert_eq!(rec["inject_key"], "KeyW");
        assert_eq!(rec["pass"], true);
        let tip = inject_key();
        assert_eq!(tip["k"], "KeyW");
        let tokens = inject_key_tokens();
        assert_eq!(tokens, 3.0);
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
