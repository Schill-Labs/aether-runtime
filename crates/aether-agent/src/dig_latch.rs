//! DigLatch — one call opens a hole at xz (not a dig script + hole mesh + nav dirty).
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
    let hole = world.spawn("hole", ["hole".into()], x, -1.0, z, 0.0, 1.0);
    bb.insert("playable.dug".into(), json!(true));
    let hash = fnv_digest(&format!("dig|{id}|{x}|{z}|{hole}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "dig_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "hole_id": hole,
        "y": -1.0,
        "technique": "dig_latch",
        "not": "dig_script_hole_mesh_nav",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "d", "x": 2, "z": 0})) as f64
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
            ("hole", "Assets/Scripts/DigHole.cs"),
            ("mesh", "Assets/Scripts/HoleMesh.cs"),
            ("nav", "Assets/Scripts/NavDirty.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("hole", "/Game/BP/DigHole"),
            ("mesh", "/Game/BP/HoleMesh"),
            ("nav", "/Game/BP/NavDirty"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("hole", "crates/game/src/dig.rs"),
            ("mesh", "crates/game/src/dig.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("hole", "res://dig_hole.gd"),
            ("mesh", "res://hole_mesh.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_a_hole() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "d", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let hole = world.tagged("hole").next().unwrap();
        assert_eq!(hole.x, 2.0);
        assert_eq!(hole.y, -1.0);
        assert_eq!(hole.z, 0.0);
        assert_eq!(bb.get("playable.dug").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (61.0, 65.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
