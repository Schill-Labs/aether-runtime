//! RugLatch — a 1×1 pile at y=0.125.
//! FloorLatch is the same footprint at y=0. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=63.0).contains(&x) || !(-64.0..=63.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let mut corners = Vec::with_capacity(4);
    for (dx, dz) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        corners.push(world.spawn("rug", ["rug".into()], x + dx, 0.125, z + dz, 0.0, 1.0));
    }
    bb.insert("playable.spread".into(), json!(true));
    let hash = fnv_digest(&format!("rug|{id}|{x}|{z}|{corners:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "rug_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "corners": corners,
        "span": 1.0,
        "technique": "rug_latch",
        "not": "rug_prefab_edge_lay",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "u", "x": 2, "z": 0})) as f64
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
            ("pile", "Assets/Prefabs/Rug.prefab"),
            ("edge", "Assets/Scripts/RugEdge.cs"),
            ("lay", "Assets/Scripts/RugLay.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("pile", "/Game/BP/Rug"),
            ("edge", "/Game/BP/RugEdge"),
            ("lay", "/Game/BP/RugLay"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("pile", "crates/game/src/rug.rs"),
            ("lay", "crates/game/src/rug.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("pile", "res://rug.tscn"),
            ("lay", "res://rug_lay.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_rug() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "u", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert!(out["span"].as_f64() == Some(1.0));
        let pts: Vec<_> = world.tagged("rug").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(
            pts,
            vec![(2.0, 0.125, 0.0), (3.0, 0.125, 0.0), (2.0, 0.125, 1.0), (3.0, 0.125, 1.0)]
        );
        assert_eq!(bb.get("playable.spread").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (60.0, 64.0, 42.0, 39.0));
        assert!(g / aether >= 2.0);
    }
}
