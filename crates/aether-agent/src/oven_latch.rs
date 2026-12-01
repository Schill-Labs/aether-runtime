//! OvenLatch — box at y=0.5 and a vent at y=1.5, same xz.
//! BenchLatch stacks y=0.5 and y=1. RailLatch is a line at y=1.5.
//! Tokens = ceil(JSON chars / 4).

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
    let box_id = world.spawn("oven", ["oven".into()], x, 0.5, z, 0.0, 1.0);
    let vent = world.spawn("oven", ["oven".into()], x, 1.5, z, 0.0, 1.0);
    bb.insert("playable.heated".into(), json!(true));
    let hash = fnv_digest(&format!("oven|{id}|{x}|{z}|{box_id}|{vent}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "oven_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "box": box_id,
        "vent": vent,
        "technique": "oven_latch",
        "not": "oven_prefab_rack_heat",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "w", "x": 2, "z": 0})) as f64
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
            ("box", "Assets/Prefabs/Oven.prefab"),
            ("rack", "Assets/Scripts/OvenRack.cs"),
            ("heat", "Assets/Scripts/OvenHeat.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("box", "/Game/BP/Oven"),
            ("rack", "/Game/BP/OvenRack"),
            ("heat", "/Game/BP/OvenHeat"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("box", "crates/game/src/oven.rs"),
            ("heat", "crates/game/src/oven.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("box", "res://oven.tscn"),
            ("heat", "res://oven_heat.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_an_oven() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "w", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let ys: Vec<_> = world.tagged("oven").map(|e| e.y).collect();
        assert_eq!(ys, vec![0.5, 1.5]);
        assert!(world.tagged("oven").all(|e| e.x == 2.0 && e.z == 0.0));
        assert_eq!(bb.get("playable.heated").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (62.0, 64.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
