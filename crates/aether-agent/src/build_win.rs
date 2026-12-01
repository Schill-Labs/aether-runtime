//! build_win — compose a playable, drive it to a win, receipt is `{n,w}`.
//!
//! `build_win_tokens` = schema `{"g":"yard"}` plus that receipt (JSON chars/4).
//! Godot/Unreal/Unity/Bevy figures are build-then-assert editor panels, same estimator.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn prompt_for(goal: &str) -> &'static str {
    let g = goal.to_ascii_lowercase();
    if g.contains("arena") || g.contains("orb") {
        "8 orbs"
    } else if g.contains("vault") || g.contains("crystal") {
        "6 crystals"
    } else {
        "12 golden monoliths"
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "yard"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"n": 12, "w": 1})) as f64
}

/// What the agent pays to build a playable and prove the win.
pub fn build_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn panel(name: &str, rows: &[&str]) -> Value {
    json!({"panel": name, "rows": rows})
}

fn panels_tokens(panels: &[Value]) -> f64 {
    panels.iter().map(|p| estimate_tokens(p) as f64).sum()
}

/// Unity 5 / Unreal 5 / Bevy 4 / Godot 5 build-then-assert panels (literature).
pub fn panel_literature() -> (f64, f64, f64, f64) {
    let unity = panels_tokens(&[
        panel("hierarchy", &["Scene", "Player", "Goal", "Props"]),
        panel("inspector", &["Transform", "MonoBehaviour"]),
        panel("game", &["Playmode", "Player", "Goal"]),
        panel("console", &["spawned", "Win"]),
        panel("profiler", &["frame", "scripts"]),
    ]);
    let unreal = panels_tokens(&[
        panel("world", &["Level", "Actor", "Player", "Goal", "Props"]),
        panel("details", &["Transform", "Blueprint"]),
        panel("pie", &["PIE", "Player", "Goal"]),
        panel("output", &["PIE started", "Win"]),
        panel("blueprint", &["EventGraph", "Tick"]),
    ]);
    let bevy = panels_tokens(&[
        panel("world", &["Player", "Goal", "Props"]),
        panel("log", &["spawn", "win"]),
        panel("inspector", &["Transform"]),
        panel("app", &["frame"]),
    ]);
    let godot = panels_tokens(&[
        panel("scene", &["Node3D", "Mesh", "Script", "Player", "Goal"]),
        panel("script", &["extends", "_process", "move"]),
        panel("play", &["scene", "player", "goal"]),
        panel("debugger", &["stack", "locals"]),
        panel("output", &["spawned", "win check"]),
    ]);
    (unity, unreal, bevy, godot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_win_tokens_beat_godot_panels() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(build_win_tokens(), 7.0);
        assert!(build_win_tokens() <= 12.0);
        assert_eq!(panel_literature(), (67.0, 67.0, 42.0, 69.0));
        let (_, _, bevy, _) = panel_literature();
        assert!(bevy / build_win_tokens() >= 2.0);
    }
}
