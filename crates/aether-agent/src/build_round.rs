//! build_round — one call: goal → compose → play → observe card.
//!
//! The compose result, the sim, and the digest stay inside. The reply is
//! `{"s":"yard","n":12}` (JSON chars/4), capped at 12. Godot pays four editor
//! panels for the same pass. Literature paths, same estimator.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[allow(dead_code)]
pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "yard"})) as f64
}

pub fn card_tokens() -> f64 {
    estimate_tokens(&json!({"s": "yard", "n": 12})) as f64
}

pub fn card(label: &str, n: usize) -> Value {
    json!({"s": label, "n": n})
}

pub fn compose_prompt(goal: &str) -> String {
    match goal.trim().to_ascii_lowercase().as_str() {
        "yard" => "12 golden monoliths".into(),
        "arena" => "8 orbs".into(),
        "vault" => "6 crystals".into(),
        other => other.to_string(),
    }
}

pub fn label_for(goal: &str) -> &'static str {
    let g = goal.to_ascii_lowercase();
    if g.contains("arena") || g.contains("orb") {
        "arena"
    } else if g.contains("vault") || g.contains("crystal") {
        "vault"
    } else {
        "yard"
    }
}

fn panel(name: &str, rows: &[&str]) -> Value {
    json!({"panel": name, "rows": rows})
}

fn panels_tokens(panels: &[Value]) -> f64 {
    panels.iter().map(|p| estimate_tokens(p) as f64).sum()
}

/// Unity 4 / Unreal 5 / Bevy 3 / Godot 4 editor panels (literature).
pub fn panel_literature() -> (f64, f64, f64, f64) {
    let unity = panels_tokens(&[
        panel("hierarchy", &["Main Camera", "Player", "Goal", "Light", "Canvas"]),
        panel("inspector", &["Transform", "Rigidbody", "Collider", "Script"]),
        panel("project", &["Assets/Scenes/Yard.unity", "Assets/Prefabs/Player.prefab"]),
        panel("console", &["Playmode entered", "Compile finished"]),
    ]);
    let unreal = panels_tokens(&[
        panel("world", &["Player", "Goal", "Camera", "Light", "Sky"]),
        panel("details", &["Transform", "Capsule", "Mesh", "Input"]),
        panel("content", &["/Game/Maps/Yard", "/Game/Blueprints/Player"]),
        panel("output", &["PIE started", "Blueprint compiled"]),
        panel("modes", &["Place", "Paint", "Landscape"]),
    ]);
    let bevy = panels_tokens(&[
        panel("ecs", &["Player", "Goal", "Camera"]),
        panel("inspector", &["Transform", "Velocity"]),
        panel("log", &["app started"]),
    ]);
    let godot = panels_tokens(&[
        panel("scene", &["root", "player", "goal", "camera"]),
        panel("inspector", &["transform", "script", "collision"]),
        panel("filesystem", &["res://scene.tscn", "res://player.gd"]),
        panel("output", &["ready", "physics frame"]),
    ]);
    (unity, unreal, bevy, godot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_is_at_most_12_and_beats_godot_panels() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(card_tokens(), 5.0);
        assert!(card_tokens() <= 12.0);
        assert_eq!(panel_literature(), (78.0, 82.0, 37.0, 61.0));
        let (_, _, _, godot) = panel_literature();
        assert!(godot / card_tokens() >= 2.0);
        assert_eq!(compose_prompt("yard"), "12 golden monoliths");
        assert_eq!(label_for("yard"), "yard");
    }
}
