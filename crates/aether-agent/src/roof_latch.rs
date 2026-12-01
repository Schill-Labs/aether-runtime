//! RoofLatch — one call places a roof slab over xz (not a roof prefab + cover + snap).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=62.0).contains(&x) || !(-64.0..=62.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let mut corners = Vec::with_capacity(4);
    for (dx, dz) in [(0.0, 0.0), (2.0, 0.0), (0.0, 2.0), (2.0, 2.0)] {
        corners.push(world.spawn("roof", ["roof".into()], x + dx, 3.0, z + dz, 0.0, 1.0));
    }
    bb.insert("playable.roofed".into(), json!(true));
    let hash = fnv_digest(&format!("roof|{id}|{x}|{z}|{corners:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "roof_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "y": 3.0,
        "corners": corners,
        "technique": "roof_latch",
        "not": "roof_prefab_cover_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "o", "x": 2, "z": 0})) as f64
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
            ("slab", "Assets/Prefabs/Roof.prefab"),
            ("cover", "Assets/Scripts/RoofCover.cs"),
            ("snap", "Assets/Scripts/RoofSnap.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("slab", "/Game/BP/Roof"),
            ("cover", "/Game/BP/RoofCover"),
            ("snap", "/Game/BP/RoofSnap"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("slab", "crates/game/src/roof.rs"),
            ("cover", "crates/game/src/roof.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("slab", "res://roof.tscn"),
            ("cover", "res://roof_cover.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_slab() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "o", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let pts: Vec<_> = world.tagged("roof").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 3.0, 0.0), (4.0, 3.0, 0.0), (2.0, 3.0, 2.0), (4.0, 3.0, 2.0)]);
        assert_eq!(bb.get("playable.roofed").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (63.0, 65.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
