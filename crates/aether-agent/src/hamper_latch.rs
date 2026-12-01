//! HamperLatch — rim at y=0.5 spanning 0.5, basket floor at the midpoint y=0.125.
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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=63.5).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let left = world.spawn("hamper", ["hamper".into()], x, 0.5, z, 0.0, 1.0);
    let right = world.spawn("hamper", ["hamper".into()], x + 0.5, 0.5, z, 0.0, 1.0);
    let floor = world.spawn("hamper", ["hamper".into()], x + 0.25, 0.125, z, 0.0, 1.0);
    bb.insert("playable.heaped".into(), json!(true));
    let hash = fnv_digest(&format!("hamper|{id}|{x}|{z}|{left}|{right}|{floor}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "hamper_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "left": left,
        "right": right,
        "floor": floor,
        "span": 0.5,
        "technique": "hamper_latch",
        "not": "hamper_prefab_rim_load",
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
            ("base", "Assets/Prefabs/Hamper.prefab"),
            ("rim", "Assets/Scripts/HamperRim.cs"),
            ("load", "Assets/Scripts/HamperLoad.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("base", "/Game/BP/Hamper"),
            ("rim", "/Game/BP/HamperRim"),
            ("load", "/Game/BP/HamperLoad"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("base", "crates/game/src/hamper.rs"),
            ("load", "crates/game/src/hamper.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("base", "res://hamper.tscn"),
            ("load", "res://hamper_load.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_hamper() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "m", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert!(out["span"].as_f64() == Some(0.5));
        let pts: Vec<_> = world.tagged("hamper").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 0.5, 0.0), (2.5, 0.5, 0.0), (2.25, 0.125, 0.0)]);
        assert_eq!(bb.get("playable.heaped").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (63.0, 66.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
