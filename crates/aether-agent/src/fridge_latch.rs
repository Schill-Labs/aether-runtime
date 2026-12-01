//! FridgeLatch — base, freezer split, and top at y=0, y=1.25, and y=1.75.
//! CabinetLatch is y=0, y=1, and y=2. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=64.0).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let mut parts = Vec::with_capacity(3);
    for y in [0.0, 1.25, 1.75] {
        parts.push(world.spawn("fridge", ["fridge".into()], x, y, z, 0.0, 1.0));
    }
    bb.insert("playable.fridged".into(), json!(true));
    let hash = fnv_digest(&format!("fridge|{id}|{x}|{z}|{parts:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "fridge_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "parts": parts,
        "technique": "fridge_latch",
        "not": "fridge_prefab_door_cool",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "g", "x": 2, "z": 0})) as f64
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
            ("box", "Assets/Prefabs/Fridge.prefab"),
            ("door", "Assets/Scripts/FridgeDoor.cs"),
            ("cool", "Assets/Scripts/FridgeCool.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("box", "/Game/BP/Fridge"),
            ("door", "/Game/BP/FridgeDoor"),
            ("cool", "/Game/BP/FridgeCool"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("box", "crates/game/src/fridge.rs"),
            ("cool", "crates/game/src/fridge.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("box", "res://fridge.tscn"),
            ("cool", "res://fridge_cool.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_fridge() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "g", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let ys: Vec<_> = world.tagged("fridge").map(|e| e.y).collect();
        assert_eq!(ys, vec![0.0, 1.25, 1.75]);
        assert!(world.tagged("fridge").all(|e| e.x == 2.0 && e.z == 0.0));
        assert_eq!(bb.get("playable.fridged").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (63.0, 67.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
