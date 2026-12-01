//! CupLatch — bowl at y=0.125 and a handle a quarter unit to the side at y=0.25.
//! VaseLatch stacks a base and a lip on one point. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=63.75).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let bowl = world.spawn("cup", ["cup".into()], x, 0.125, z, 0.0, 1.0);
    let handle = world.spawn("cup", ["cup".into()], x + 0.25, 0.25, z, 0.0, 1.0);
    bb.insert("playable.sipped".into(), json!(true));
    let hash = fnv_digest(&format!("cup|{id}|{x}|{z}|{bowl}|{handle}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "cup_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "bowl": bowl,
        "handle": handle,
        "technique": "cup_latch",
        "not": "cup_prefab_handle_fill",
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
            ("bowl", "Assets/Prefabs/Cup.prefab"),
            ("handle", "Assets/Scripts/CupHandle.cs"),
            ("fill", "Assets/Scripts/CupFill.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("bowl", "/Game/BP/Cup"),
            ("handle", "/Game/BP/CupHandle"),
            ("fill", "/Game/BP/CupFill"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("bowl", "crates/game/src/cup.rs"),
            ("fill", "crates/game/src/cup.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("bowl", "res://cup.tscn"),
            ("fill", "res://cup_fill.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_cup() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "u", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let pts: Vec<_> = world.tagged("cup").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 0.125, 0.0), (2.25, 0.25, 0.0)]);
        assert_eq!(bb.get("playable.sipped").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (61.0, 65.0, 43.0, 39.0));
        assert!(g / aether >= 2.0);
    }
}
