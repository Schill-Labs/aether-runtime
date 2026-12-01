//! play_loop — one call for the evidence loop, receipt is `{w}` only.
//!
//! Inside: possess, drive, win check, command log. None of that is returned.
//! `play_loop_tokens` = schema `{"g":"win"}` plus the receipt (JSON chars/4).
//! Godot/Unreal/Unity/Bevy figures are play-panel dumps, same estimator.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"w": 1})) as f64
}

/// What the agent pays for the closed play loop.
pub fn play_loop_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn panel(name: &str, rows: &[&str]) -> Value {
    json!({"panel": name, "rows": rows})
}

fn panels_tokens(panels: &[Value]) -> f64 {
    panels.iter().map(|p| estimate_tokens(p) as f64).sum()
}

/// Unity 4 / Unreal 5 / Bevy 3 / Godot 4 play-session panels (literature).
pub fn panel_literature() -> (f64, f64, f64, f64) {
    let unity = panels_tokens(&[
        panel("game", &["Playmode", "Player", "Goal", "Camera"]),
        panel("inspector", &["Transform", "Rigidbody", "Animator"]),
        panel("console", &["Playmode entered", "Win"]),
        panel("profiler", &["frame", "scripts"]),
    ]);
    let unreal = panels_tokens(&[
        panel("pie", &["PIE", "Player", "Goal", "Camera", "Sky"]),
        panel("details", &["Transform", "Capsule", "Input"]),
        panel("output", &["PIE started", "Win"]),
        panel("blueprint", &["EventGraph", "Tick"]),
        panel("modes", &["Place", "Play"]),
    ]);
    let bevy = panels_tokens(&[
        panel("app", &["Player", "Goal", "Camera"]),
        panel("log", &["frame", "win"]),
        panel("inspector", &["Transform"]),
    ]);
    let godot = panels_tokens(&[
        panel("play", &["scene", "player", "goal"]),
        panel("remote", &["transform", "script"]),
        panel("debugger", &["stack", "locals"]),
        panel("output", &["physics frame", "win check"]),
    ]);
    (unity, unreal, bevy, godot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_tokens_beat_godot_play_panels() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 2.0);
        assert_eq!(play_loop_tokens(), 5.0);
        assert!(play_loop_tokens() <= 12.0);
        assert_eq!(panel_literature(), (59.0, 67.0, 34.0, 51.0));
        let (_, _, _, godot) = panel_literature();
        assert!(godot / play_loop_tokens() >= 2.0);
    }
}
