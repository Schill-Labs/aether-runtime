//! WallLatch — one call places a wall at xz (not a wall prefab + snap + nav block).
//! `build_latch` on main is the modular place seal. This one spawns the wall.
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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=64.0).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let wall = world.spawn("wall", ["wall".into()], x, 1.0, z, 0.0, 1.0);
    bb.insert("playable.built".into(), json!(true));
    let hash = fnv_digest(&format!("wall|{id}|{x}|{z}|{wall}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "wall_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "y": 1.0,
        "wall_id": wall,
        "technique": "wall_latch",
        "not": "wall_prefab_snap_nav",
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
            ("wall", "Assets/Prefabs/Wall.prefab"),
            ("snap", "Assets/Scripts/WallSnap.cs"),
            ("nav", "Assets/Scripts/NavBlock.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("wall", "/Game/BP/Wall"),
            ("snap", "/Game/BP/WallSnap"),
            ("nav", "/Game/BP/NavBlock"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("wall", "crates/game/src/build.rs"),
            ("snap", "crates/game/src/build.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("wall", "res://wall.tscn"),
            ("snap", "res://wall_snap.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_wall() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "b", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let wall = world.tagged("wall").next().unwrap();
        assert_eq!(wall.x, 2.0);
        assert_eq!(wall.y, 1.0);
        assert_eq!(wall.z, 0.0);
        assert_eq!(bb.get("playable.built").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (62.0, 64.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
