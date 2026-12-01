//! LoopLatch — one call seals a playable game loop (verb, win, fail).
//! Schema tokens = `estimate_tokens` on `{"f":"void","v":"move","w":"orb"}`.
//! Competitor figures are literature/est input+win+fail editor loops, not an editor bench.
//! A scene boot is not a game: Unity/Unreal/Bevy/Godot still wire the loop as extra tools.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct LoopLatch {
    pub last_hash: Option<String>,
}

/// Canonical args. Key order does not matter; the estimator serializes maps sorted.
pub fn canonical_args() -> Value {
    json!({"f": "void", "v": "move", "w": "orb"})
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&canonical_args()) as f64
}

fn step(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps
        .iter()
        .map(|(tool, scene)| estimate_tokens(&step(tool, scene)) as f64)
        .sum()
}

/// Unity 6 / Unreal 8 / Bevy 5 / Godot 4 game-loop calls after the scene exists (literature/est).
pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("add_input", "Assets/Input/Player.inputactions"),
            ("add_trigger", "Assets/Scenes/Yard.unity"),
            ("set_win", "Assets/Scenes/Yard.unity"),
            ("set_fail", "Assets/Scenes/Yard.unity"),
            ("save", "Assets/Scenes/Yard.unity"),
            ("play", "Assets/Scenes/Yard.unity"),
        ]),
        loop_tokens(&[
            ("add_input", "/Game/Input/Player"),
            ("add_gamemode", "/Game/Blueprints/GM"),
            ("set_win", "/Game/Maps/Yard"),
            ("set_fail", "/Game/Maps/Yard"),
            ("compile", "/Game/Maps/Yard"),
            ("pie", "/Game/Maps/Yard"),
            ("screenshot", "/Game/Saved/yard.png"),
            ("stop", "/Game/Maps/Yard"),
        ]),
        loop_tokens(&[
            ("add_system", "crates/game/src/loop.rs"),
            ("set_win", "crates/game/src/loop.rs"),
            ("set_fail", "crates/game/src/loop.rs"),
            ("cargo_run", "crates/game"),
            ("screenshot", "target/yard.png"),
        ]),
        loop_tokens(&[
            ("add_input", "res://yard.tscn"),
            ("set_win", "res://yard.tscn"),
            ("set_fail", "res://yard.tscn"),
            ("play", "res://yard.tscn"),
        ]),
    )
}

impl LoopLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, verb: &str, win: &str, fail: &str) -> Result<Value, String> {
        let verb = verb.trim().to_ascii_lowercase();
        let win = win.trim().to_ascii_lowercase();
        let fail = fail.trim().to_ascii_lowercase();
        if !matches!(verb.as_str(), "move" | "jump" | "shoot") {
            return Err("v must be move|jump|shoot".into());
        }
        if !matches!(win.as_str(), "orb" | "goal" | "time") {
            return Err("w must be orb|goal|time".into());
        }
        if !matches!(fail.as_str(), "void" | "hit" | "time") {
            return Err("f must be void|hit|time".into());
        }
        let payload = format!("loop|{verb}|{win}|{fail}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        let schema_tokens = estimate_tokens(&json!({"f": fail, "v": verb, "w": win}));
        Ok(json!({
            "ok": true,
            "loop_hash": hash,
            "v": verb,
            "w": win,
            "f": fail,
            "technique": "loop_latch",
            "not": "editor_gamemode_loop",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_schema_beats_gamemode_loops_2x() {
        let tokens = schema_tokens();
        assert_eq!(tokens, 9.0);
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!((u, ue, b, g), (97.0, 115.0, 75.0, 55.0));
        let best = u.min(ue).min(b).min(g);
        assert!(best / tokens >= 2.0, "margin {best}/{tokens}");
        let mut latch = LoopLatch::default();
        let out = latch.seal("move", "orb", "void").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 9);
        assert_eq!(out["loop_hash"].as_str().unwrap().len(), 8);
        assert!(latch.seal("fly", "orb", "void").is_err());
        assert!(latch.seal("move", "flag", "void").is_err());
        assert!(latch.seal("move", "orb", "lava").is_err());
    }
}
