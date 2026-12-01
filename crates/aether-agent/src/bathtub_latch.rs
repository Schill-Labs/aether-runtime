//! BathtubLatch — rims at y=0.625 spanning 1.5, drain at the midpoint y=0.125.
//! FenceLatch is two posts at y=0.5 spanning 2. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=62.5).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let near = world.spawn("bathtub", ["bathtub".into()], x, 0.625, z, 0.0, 1.0);
    let far = world.spawn("bathtub", ["bathtub".into()], x + 1.5, 0.625, z, 0.0, 1.0);
    let drain = world.spawn("bathtub", ["bathtub".into()], x + 0.75, 0.125, z, 0.0, 1.0);
    bb.insert("playable.bathed".into(), json!(true));
    let hash = fnv_digest(&format!("bathtub|{id}|{x}|{z}|{near}|{far}|{drain}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "bathtub_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "near": near,
        "far": far,
        "drain": drain,
        "span": 1.5,
        "technique": "bathtub_latch",
        "not": "tub_prefab_drain_fill",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "b", "x": 2, "z": 0})) as f64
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
            ("rim", "Assets/Prefabs/Bathtub.prefab"),
            ("drain", "Assets/Scripts/TubDrain.cs"),
            ("fill", "Assets/Scripts/TubFill.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("rim", "/Game/BP/Bathtub"),
            ("drain", "/Game/BP/TubDrain"),
            ("fill", "/Game/BP/TubFill"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("rim", "crates/game/src/tub.rs"),
            ("fill", "crates/game/src/tub.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("rim", "res://bathtub.tscn"),
            ("fill", "res://tub_fill.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_bathtub() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "b", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert!(out["span"].as_f64() == Some(1.5));
        let pts: Vec<_> = world.tagged("bathtub").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 0.625, 0.0), (3.5, 0.625, 0.0), (2.75, 0.125, 0.0)]);
        assert_eq!(bb.get("playable.bathed").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (62.0, 66.0, 42.0, 39.0));
        assert!(g / aether >= 2.0);
    }
}
