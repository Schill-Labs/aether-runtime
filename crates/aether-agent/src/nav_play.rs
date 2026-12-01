//! Nav/physics half of eval:game-build.
//!
//! The checked-in recording lists the tools the harness actually ran.
//! Tokens are ceil(JSON chars / 4) on that list. Competitors are
//! `steps_literature` times one `editor_play` payload (literature floor).

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/nav-physics-playable.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("nav-physics recording")
}

pub fn loop_tokens() -> f64 {
    let row = recording();
    estimate_tokens(&row["loop"]) as f64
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
    fn recorded_loop_beats_editor_steps() {
        let row = recording();
        assert_eq!(row["pass"], true);
        assert_eq!(row["path_follow_ok"], true);
        assert_eq!(row["loop"].as_array().unwrap().len(), 10);
        let tokens = loop_tokens();
        assert_eq!(tokens, 30.0);
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
