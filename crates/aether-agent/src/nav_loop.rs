//! Nav loop length from the nav/physics eval.
//!
//! `loop` length becomes `{k}`. Tokens = ceil(JSON chars / 4).
//! Competitors are `steps_literature` times one `editor_play` payload.
//! Not the hop count and not the 45 FPS density stub.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/nav-physics-playable.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("nav recording")
}

pub fn nav_loop() -> Value {
    let n = recording()["loop"].as_array().map(|a| a.len()).unwrap_or(0) as u64;
    json!({"k": n})
}

pub fn nav_loop_tokens() -> f64 {
    estimate_tokens(&nav_loop()) as f64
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
    fn recorded_nav_loop_beats_editor_steps() {
        let rec = recording();
        let names = rec["loop"].as_array().unwrap();
        assert_eq!(names.len(), 10);
        assert_eq!(names[0], "plan");
        assert_eq!(names[names.len() - 1], "inject_key");
        assert_eq!(rec["path_length"], 2);
        let tip = nav_loop();
        assert_eq!(tip["k"], 10);
        let tokens = nav_loop_tokens();
        assert_eq!(tokens, 2.0);
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
