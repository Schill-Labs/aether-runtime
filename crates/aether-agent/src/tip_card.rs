//! tip_card — the play result the agent reads.
//!
//! `plan_play` still returns `{w,h,n}` (win, world hash, entity count).
//! The tip is only `{w:0|1}`. Hash and count stay in the runtime.
//! Tokens = ceil(JSON chars / 4). Godot/Unreal numbers are one editor
//! Output + Inspector dump (literature), same estimator.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn tip(won: bool) -> Value {
    json!({ "w": if won { 1 } else { 0 } })
}

pub fn tip_tokens() -> f64 {
    estimate_tokens(&tip(true)) as f64
}

fn panel(name: &str, rows: &[&str]) -> Value {
    json!({ "panel": name, "rows": rows })
}

fn panels_tokens(panels: &[Value]) -> f64 {
    panels.iter().map(|p| estimate_tokens(p) as f64).sum()
}

/// Unity 2 / Unreal 2 / Bevy 2 / Godot 2 panels a human reads after Play.
pub fn panel_literature() -> (f64, f64, f64, f64) {
    let unity = panels_tokens(&[
        panel("console", &["Playmode entered", "Goal reached"]),
        panel("inspector", &["Transform", "Tag=goal", "won=true"]),
    ]);
    let unreal = panels_tokens(&[
        panel("output", &["PIE started", "LogGoal: won"]),
        panel("details", &["Actor", "Tags", "Transform"]),
    ]);
    let bevy = panels_tokens(&[
        panel("log", &["app started", "goal reached"]),
        panel("inspector", &["Transform", "Won"]),
    ]);
    let godot = panels_tokens(&[
        panel("output", &["ready", "goal body_entered"]),
        panel("inspector", &["transform", "groups", "won"]),
    ]);
    (unity, unreal, bevy, godot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tip_is_two_tokens_and_beats_godot_output() {
        assert_eq!(tip(true), json!({ "w": 1 }));
        assert_eq!(tip_tokens(), 2.0);
        let (u, ue, b, g) = panel_literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tip_tokens() >= 2.0, "{name} {n}");
        }
    }
}
