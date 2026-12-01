//! DeskLatch — one call places a 2-unit work surface at y=0.75.
//! TableLatch is a 1×1 square of four corners at the same height.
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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=62.0).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let a = world.spawn("desk", ["desk".into()], x, 0.75, z, 0.0, 1.0);
    let b = world.spawn("desk", ["desk".into()], x + 2.0, 0.75, z, 0.0, 1.0);
    bb.insert("playable.desked".into(), json!(true));
    let hash = fnv_digest(&format!("desk|{id}|{x}|{z}|{a}|{b}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "desk_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "span": 2.0,
        "end_a": a,
        "end_b": b,
        "technique": "desk_latch",
        "not": "desk_prefab_hutch_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "k", "x": 2, "z": 0})) as f64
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
            ("top", "Assets/Prefabs/Desk.prefab"),
            ("hutch", "Assets/Scripts/DeskHutch.cs"),
            ("snap", "Assets/Scripts/DeskSnap.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("top", "/Game/BP/Desk"),
            ("hutch", "/Game/BP/DeskHutch"),
            ("snap", "/Game/BP/DeskSnap"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("top", "crates/game/src/desk.rs"),
            ("hutch", "crates/game/src/desk.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("top", "res://desk.tscn"),
            ("hutch", "res://desk_hutch.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_desk() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "k", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["span"].as_f64(), Some(2.0));
        let pts: Vec<_> = world.tagged("desk").map(|e| (e.x, e.y)).collect();
        assert_eq!(pts, vec![(2.0, 0.75), (4.0, 0.75)]);
        assert!(world.tagged("desk").all(|e| e.z == 0.0));
        assert_eq!(bb.get("playable.desked").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (62.0, 65.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
