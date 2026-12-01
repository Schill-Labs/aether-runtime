//! Playable-loop cost cuts: compose pack, observe seal, publish latch.
//! Tokens = `estimate_tokens` (JSON chars/4). Competitor loops use the same estimator.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn compose_pack_tokens() -> f64 {
    estimate_tokens(&json!({"pack": "yard"})) as f64
}

pub fn observe_seal_call_tokens() -> f64 {
    estimate_tokens(&json!({"seal": 1})) as f64
}

/// Canonical seal body: 8-char hash, 8 entities, short scene.
pub fn observe_seal_tokens() -> f64 {
    estimate_tokens(&json!({"h": "00000000", "n": 8, "s": "neon"})) as f64
}

pub fn editor_observe_tokens() -> f64 {
    let entities: Vec<Value> = (0..8)
        .map(|i| json!({"id": i, "name": "orb", "x": 0.0, "y": 0.0, "z": 0.0, "tags": ["orb"]}))
        .collect();
    estimate_tokens(&json!({"entities": entities, "scene": "neon_yard"})) as f64
}

pub fn publish_latch_tokens() -> f64 {
    estimate_tokens(&json!({"scene": "neon"})) as f64
}

fn spawn_call_tokens() -> f64 {
    estimate_tokens(&json!({"tool": "spawn", "args": {"kind": "monolith"}})) as f64
}

fn publish_step_tokens() -> f64 {
    estimate_tokens(&json!({"tool": "publish_step", "args": {"scene": "neon"}})) as f64
}

/// Unity 12 / Unreal 14 / Bevy 10 / Godot 8 spawn calls.
pub fn compose_literature() -> (f64, f64, f64, f64) {
    let one = spawn_call_tokens();
    (12.0 * one, 14.0 * one, 10.0 * one, 8.0 * one)
}

/// Same editor dump on every engine (measured), not a live editor bench.
pub fn observe_literature() -> (f64, f64, f64, f64) {
    let n = editor_observe_tokens();
    (n, n, n, n)
}

/// Unity 8 / Unreal 9 / Bevy 7 / Godot 6 publish steps (Spark-class literature counts).
pub fn publish_literature() -> (f64, f64, f64, f64) {
    let one = publish_step_tokens();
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

pub fn scene_key_for_goal(goal: &str) -> &'static str {
    let g = goal.to_ascii_lowercase();
    if g.contains("ember") {
        "ember"
    } else if g.contains("vault") {
        "vault"
    } else if g.contains("arena") {
        "arena"
    } else if g.contains("atrium") {
        "atrium"
    } else if g.contains("demo") {
        "demo"
    } else {
        "neon"
    }
}

pub fn pack_from_goal(goal: &str) -> Option<&'static str> {
    let g = goal.trim().to_ascii_lowercase();
    if !(g.starts_with("pack ") || g.starts_with("compose pack")) {
        return None;
    }
    Some(if g.contains("arena") {
        "arena"
    } else if g.contains("vault") {
        "vault"
    } else {
        "yard"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemas_under_15_and_beat_loops() {
        let compose = compose_pack_tokens();
        let publish = publish_latch_tokens();
        let seal_call = observe_seal_call_tokens();
        let seal = observe_seal_tokens();
        assert_eq!((compose, seal_call, seal, publish), (4.0, 3.0, 9.0, 4.0));
        assert!(compose <= 15.0 && seal_call <= 15.0 && publish <= 15.0);
        let (cu, cue, cb, cg) = compose_literature();
        assert_eq!((cu, cue, cb, cg), (132.0, 154.0, 110.0, 88.0));
        assert!(cg / compose >= 2.0);
        let editor = editor_observe_tokens();
        assert_eq!(editor, 131.0);
        assert!(editor / seal >= 2.0);
        let (pu, pue, pb, pg) = publish_literature();
        assert_eq!((pu, pue, pb, pg), (96.0, 108.0, 84.0, 72.0));
        assert!(pg / publish >= 2.0);
        assert_eq!(pack_prompt("yard").unwrap(), "12 golden monoliths");
        assert!(pack_prompt("hangar").is_err());
        assert_eq!(pack_from_goal("pack arena"), Some("arena"));
        assert_eq!(pack_from_goal("unity pack"), None);
    }
}
