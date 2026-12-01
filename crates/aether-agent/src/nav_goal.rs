//! Goal string from the nav/physics eval.
//!
//! `goal` becomes `{g}`. Tokens = ceil(JSON chars / 4).
//! Competitors are `steps_literature` times one `editor_play` payload.
//! Not the orb-rush goal and not the 45 FPS density stub.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/nav-physics-playable.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("nav recording")
}

pub fn nav_goal() -> Value {
    json!({"g": recording()["goal"].as_str().unwrap_or("")})
}

pub fn nav_goal_tokens() -> f64 {
    estimate_tokens(&nav_goal()) as f64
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
    fn recorded_nav_goal_beats_editor_steps() {
        let rec = recording();
        assert_eq!(rec["goal"], "pathfollow scout with physics knock");
        assert_eq!(rec["pass"], true);
        let tip = nav_goal();
        assert_eq!(tip["g"], "pathfollow scout with physics knock");
        let tokens = nav_goal_tokens();
        assert_eq!(tokens, 11.0);
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
