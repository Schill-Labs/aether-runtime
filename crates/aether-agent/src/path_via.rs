//! Path label from the nav/physics eval.
//!
//! `path_via` becomes `{v}`. Tokens = ceil(JSON chars / 4).
//! Competitors are `steps_literature` times one `editor_play` payload.
//! Not the 45 FPS density stub. Distinct from the hop count.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../../evals/recordings/nav-physics-playable.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("nav recording")
}

pub fn path_via() -> Value {
    json!({"v": recording()["path_via"].as_str().unwrap_or("")})
}

pub fn path_via_tokens() -> f64 {
    estimate_tokens(&path_via()) as f64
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
    fn recorded_path_via_beats_editor_steps() {
        let rec = recording();
        assert_eq!(rec["path_via"], "navmesh");
        assert_eq!(rec["path_length"], 2);
        let tip = path_via();
        assert_eq!(tip["v"], "navmesh");
        let tokens = path_via_tokens();
        assert_eq!(tokens, 4.0);
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
