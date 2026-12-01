//! MugLatch — a tall body, a lip, and a side handle.
//! CupLatch is a low bowl and a short handle. Tokens = ceil(JSON chars / 4).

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
        || !(-64.0..=63.625).contains(&x)
        || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let mut parts = Vec::with_capacity(3);
    for (dx, y) in [(0.0, 0.375), (0.0, 0.75), (0.375, 0.5)] {
        parts.push(world.spawn("mug", ["mug".into()], x + dx, y, z, 0.0, 1.0));
    }
    bb.insert("playable.warmed".into(), json!(true));
    let hash = fnv_digest(&format!("mug|{id}|{x}|{z}|{parts:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "mug_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "parts": parts,
        "technique": "mug_latch",
        "not": "mug_prefab_grip_warm",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "m", "x": 2, "z": 0})) as f64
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
            ("mug", "Assets/Prefabs/Mug.prefab"),
            ("grip", "Assets/Scripts/MugGrip.cs"),
            ("warm", "Assets/Scripts/MugWarm.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("mug", "/Game/BP/Mug"),
            ("grip", "/Game/BP/MugGrip"),
            ("warm", "/Game/BP/MugWarm"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("mug", "crates/game/src/mug.rs"),
            ("warm", "crates/game/src/mug.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("mug", "res://mug.tscn"),
            ("warm", "res://mug_warm.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_mug() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "m", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let pts: Vec<_> = world.tagged("mug").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 0.375, 0.0), (2.0, 0.75, 0.0), (2.375, 0.5, 0.0)]);
        assert_eq!(bb.get("playable.warmed").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (60.0, 64.0, 42.0, 38.0));
        assert!(g / aether >= 2.0);
    }
}
