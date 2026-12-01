//! Schema-economy scorecard: one playable call vs literature multi-step loops.
//! Tokens = ceil(JSON chars / 4) via `estimate_tokens`. Competitor loops are
//! literature/est (same step counts as `steps_to_playable`), not an editor bench.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

fn call(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps
        .iter()
        .map(|(tool, scene)| estimate_tokens(&call(tool, scene)))
        .sum::<u32>() as f64
}

/// Canonical agent call. Inner load/camera/observe stay inside the runtime.
pub fn playable_one_shot() -> Value {
    json!({"tool": "boot_playable", "args": {"goal": "neon yard with cinematic camera"}})
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&playable_one_shot()) as f64
}

/// Unity 14 / Unreal 16 / Bevy 12 / Godot 10 — literature/est tool-arg loops.
pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    const UNITY: &[(&str, &str)] = &[
        ("create_scene", "Assets/Scenes/NeonYard.unity"),
        ("add_ground", "Assets/Scenes/NeonYard.unity"),
        ("add_player", "Assets/Scenes/NeonYard.unity"),
        ("add_camera", "Assets/Scenes/NeonYard.unity"),
        ("add_light", "Assets/Scenes/NeonYard.unity"),
        ("set_sky", "Assets/Scenes/NeonYard.unity"),
        ("place_prop", "Assets/Prefabs/Monolith.prefab"),
        ("place_orb", "Assets/Prefabs/Orb.prefab"),
        ("set_input", "Assets/Input/Player.inputactions"),
        ("save_scene", "Assets/Scenes/NeonYard.unity"),
        ("refresh", "Assets/Scenes/NeonYard.unity"),
        ("compile", "Assets/Scenes/NeonYard.unity"),
        ("enter_playmode", "Assets/Scenes/NeonYard.unity"),
        ("screenshot", "Temp/neon_yard.png"),
    ];
    const UNREAL: &[(&str, &str)] = &[
        ("create_level", "/Game/Maps/NeonYard"),
        ("add_floor", "/Game/Maps/NeonYard"),
        ("add_pawn", "/Game/Blueprints/Player"),
        ("add_camera", "/Game/Maps/NeonYard"),
        ("add_light", "/Game/Maps/NeonYard"),
        ("set_sky", "/Game/Maps/NeonYard"),
        ("place_prop", "/Game/Props/Monolith"),
        ("place_orb", "/Game/Props/Orb"),
        ("add_input", "/Game/Input/Player"),
        ("save_level", "/Game/Maps/NeonYard"),
        ("compile", "/Game/Maps/NeonYard"),
        ("pie", "/Game/Maps/NeonYard"),
        ("wait_pie", "/Game/Maps/NeonYard"),
        ("screenshot", "/Game/Saved/neon_yard.png"),
        ("stop_pie", "/Game/Maps/NeonYard"),
        ("log_capture", "/Game/Saved/neon_yard.log"),
    ];
    const BEVY: &[(&str, &str)] = &[
        ("add_plugin", "crates/game/src/main.rs"),
        ("spawn_ground", "crates/game/src/yard.rs"),
        ("spawn_player", "crates/game/src/yard.rs"),
        ("spawn_camera", "crates/game/src/yard.rs"),
        ("spawn_light", "crates/game/src/yard.rs"),
        ("set_clear", "crates/game/src/yard.rs"),
        ("spawn_prop", "crates/game/src/yard.rs"),
        ("spawn_orb", "crates/game/src/yard.rs"),
        ("add_input", "crates/game/src/yard.rs"),
        ("cargo_check", "crates/game"),
        ("cargo_run", "crates/game"),
        ("screenshot", "target/neon_yard.png"),
    ];
    const GODOT: &[(&str, &str)] = &[
        ("create_scene", "res://neon_yard.tscn"),
        ("add_ground", "res://neon_yard.tscn"),
        ("add_player", "res://neon_yard.tscn"),
        ("add_camera", "res://neon_yard.tscn"),
        ("add_light", "res://neon_yard.tscn"),
        ("set_env", "res://neon_yard.tscn"),
        ("instance_prop", "res://props/monolith.tscn"),
        ("save_scene", "res://neon_yard.tscn"),
        ("play_scene", "res://neon_yard.tscn"),
        ("screenshot", "user://neon_yard.png"),
    ];
    (
        loop_tokens(UNITY),
        loop_tokens(UNREAL),
        loop_tokens(BEVY),
        loop_tokens(GODOT),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_shot_beats_literature_loops_2x() {
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 19.0);
        assert_eq!((u, ue, b, g), (245.0, 245.0, 191.0, 160.0));
        let best = u.min(ue).min(b).min(g);
        assert!(best / aether >= 2.0, "margin {best}/{aether}");
    }
}
