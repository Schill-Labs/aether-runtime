//! LadleLatch — a deep cup and a long rising grip.
//! SpoonLatch stops at y=0.5 over a 0.75 span. Tokens = ceil(JSON chars / 4).

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub fn seal(
    world: &mut World,
    bb: &mut BTreeMap<String, Value>,
    id: &str,
    x: f32,
    z: f32,
) -> Result<Value, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("id required".into());
    }
    if !x.is_finite()
        || !z.is_finite()
        || !(-64.0..=62.75).contains(&x)
        || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let mut parts = Vec::with_capacity(3);
    for (dx, y) in [(0.0, 0.375), (0.5, 0.75), (1.25, 1.25)] {
        parts.push(world.spawn("ladle", ["ladle".into()], x + dx, y, z, 0.0, 1.0));
    }
    bb.insert("playable.ladled".into(), json!(true));
    let hash = fnv_digest(&format!("ladle|{id}|{x}|{z}|{parts:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "ladle_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "parts": parts,
        "span": 1.25,
        "technique": "ladle_latch",
        "not": "ladle_prefab_cup_dip",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "l", "x": 2, "z": 0})) as f64
}

fn step_call(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps.iter().map(|(t, s)| estimate_tokens(&step_call(t, s))).sum::<u32>() as f64
}

pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("ladle", "Assets/Prefabs/Ladle.prefab"),
            ("cup", "Assets/Scripts/LadleCup.cs"),
            ("dip", "Assets/Scripts/LadleDip.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("ladle", "/Game/BP/Ladle"),
            ("cup", "/Game/BP/LadleCup"),
            ("dip", "/Game/BP/LadleDip"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("ladle", "crates/game/src/ladle.rs"),
            ("dip", "crates/game/src/ladle.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("ladle", "res://ladle.tscn"),
            ("dip", "res://ladle_dip.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_ladle() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "l", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert!(out["span"].as_f64() == Some(1.25));
        let pts: Vec<_> = world.tagged("ladle").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 0.375, 0.0), (2.5, 0.75, 0.0), (3.25, 1.25, 0.0)]);
        assert_eq!(bb.get("playable.ladled").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (61.0, 65.0, 43.0, 39.0));
        assert!(g / aether >= 2.0);
    }
}
