//! Compose/play seals: one call in, `{h,n}` out.
//! Tokens = `estimate_tokens` (JSON chars/4). Competitor replies use the same estimator.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

/// Canonical reply: 8-char hash + count. `n=12` and `n=5` both ceil to 6.
pub fn seal_reply_tokens() -> f64 {
    estimate_tokens(&json!({"h": "00000000", "n": 12})) as f64
}

pub fn compose_schema_tokens() -> f64 {
    estimate_tokens(&json!({"pack": "yard"})) as f64
}

pub fn play_schema_tokens() -> f64 {
    estimate_tokens(&json!({"scene": "neon"})) as f64
}

fn spawn_reply_tokens() -> f64 {
    estimate_tokens(&json!({"id": 1, "kind": "monolith"})) as f64
}

fn play_step_reply_tokens() -> f64 {
    estimate_tokens(&json!({"ok": true, "tool": "load_scene"})) as f64
}

/// Unity 12 / Unreal 14 / Bevy 10 / Godot 8 spawn replies.
pub fn compose_reply_literature() -> (f64, f64, f64, f64) {
    let one = spawn_reply_tokens();
    (12.0 * one, 14.0 * one, 10.0 * one, 8.0 * one)
}

/// Unity 8 / Unreal 9 / Bevy 7 / Godot 6 step replies (boot/publish loop).
pub fn play_reply_literature() -> (f64, f64, f64, f64) {
    let one = play_step_reply_tokens();
    (8.0 * one, 9.0 * one, 7.0 * one, 6.0 * one)
}

pub fn pack_prompt(pack: &str) -> Result<&'static str, String> {
    match pack.trim().to_ascii_lowercase().as_str() {
        "yard" => Ok("12 golden monoliths"),
        "arena" => Ok("8 orbs"),
        "vault" => Ok("6 crystals"),
        _ => Err("pack must be yard|arena|vault".into()),
    }
}

pub fn scene_goal(scene: &str) -> Result<&'static str, String> {
    match scene.trim().to_ascii_lowercase().as_str() {
        "neon" | "neon_yard" => Ok("neon yard"),
        "ember" | "ember_field" => Ok("ember field"),
        "vault" => Ok("vault"),
        "arena" => Ok("arena"),
        "atrium" => Ok("atrium"),
        "demo" | "agent_demo" => Ok("agent demo"),
        _ => Err("scene must be neon|ember|vault|arena|atrium|demo".into()),
    }
}

pub fn seal_body(hash: &str, n: usize) -> Value {
    json!({"h": hash, "n": n})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reply_is_6_schema_is_4_and_beats_loops() {
        assert_eq!(seal_reply_tokens(), 6.0);
        assert_eq!(compose_schema_tokens(), 4.0);
        assert_eq!(play_schema_tokens(), 4.0);
        assert!(compose_schema_tokens() <= 15.0 && play_schema_tokens() <= 15.0);
        let (cu, cue, cb, cg) = compose_reply_literature();
        assert_eq!((cu, cue, cb, cg), (84.0, 98.0, 70.0, 56.0));
        assert!(cg / seal_reply_tokens() >= 2.0);
        let (pu, pue, pb, pg) = play_reply_literature();
        assert_eq!((pu, pue, pb, pg), (64.0, 72.0, 56.0, 48.0));
        assert!(pg / seal_reply_tokens() >= 2.0);
    }
}
