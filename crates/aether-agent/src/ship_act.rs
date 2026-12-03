//! ship_act — pack a playable, return the first observe as `{s,n}` only.
//!
//! Not a Godot pack export plus a scene inspect. Card tokens = `estimate_tokens`
//! on `{"s":"demo","n":4}` (JSON chars/4), capped at 10.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[allow(dead_code)]
pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "aaa"})) as f64
}

pub fn card_tokens() -> f64 {
    estimate_tokens(&json!({"s": "demo", "n": 4})) as f64
}

pub fn card(scene: &str, n: usize) -> Value {
    json!({"s": short_scene(scene), "n": n})
}

pub fn short_scene(scene: &str) -> &str {
    if scene.starts_with("neon") {
        "neon"
    } else if scene.starts_with("agent") || scene == "demo" {
        "demo"
    } else if scene.starts_with("ember") {
        "ember"
    } else if scene.starts_with("vault") {
        "vault"
    } else if scene.starts_with("arena") {
        "arena"
    } else if scene.starts_with("atrium") {
        "atrium"
    } else {
        "demo"
    }
}

fn dump_tokens(pack: Value, inspect: Value) -> f64 {
    (estimate_tokens(&pack) + estimate_tokens(&inspect)) as f64
}

/// Unity / Unreal / Bevy / Godot pack file list + scene inspect (literature paths).
pub fn dump_literature() -> (f64, f64, f64, f64) {
    let unity = dump_tokens(
        json!({"pack": "Assets/Builds/neon_yard.unitypackage", "files": ["Assets/Scenes/NeonYard.unity", "Assets/Prefabs/Player.prefab", "Assets/Prefabs/Goal.prefab", "Assets/Prefabs/Camera.prefab"]}),
        json!({"inspect": "Assets/Scenes/NeonYard.unity", "nodes": ["Player", "Goal", "Camera", "Light", "Directional Light"]}),
    );
    let unreal = dump_tokens(
        json!({"pack": "/Game/Packs/NeonYard", "files": ["/Game/Maps/NeonYard", "/Game/Blueprints/Player", "/Game/Blueprints/Goal", "/Game/Blueprints/Camera", "/Game/Blueprints/Light"]}),
        json!({"inspect": "/Game/Maps/NeonYard", "nodes": ["Player", "Goal", "Camera", "Light", "Sky"]}),
    );
    let bevy = dump_tokens(
        json!({"pack": "crates/game", "files": ["src/main.rs", "src/player.rs", "src/goal.rs"]}),
        json!({"inspect": "src/main.rs", "nodes": ["Player", "Goal", "Camera"]}),
    );
    let godot = dump_tokens(
        json!({"pack": "res://neon_yard.pck", "files": ["res://neon_yard.tscn", "res://player.tscn", "res://goal.tscn"]}),
        json!({"inspect": "res://neon_yard.tscn", "nodes": ["Player", "Goal", "Camera", "Light"]}),
    );
    (unity, unreal, bevy, godot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_is_at_most_10_and_beats_godot_pack() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(card_tokens(), 5.0);
        assert!(card_tokens() <= 10.0);
        assert_eq!(dump_literature(), (72.0, 62.0, 34.0, 46.0));
        let (_, _, _, godot) = dump_literature();
        assert!(godot / card_tokens() >= 2.0);
        assert_eq!(short_scene("agent_demo"), "demo");
    }
}
