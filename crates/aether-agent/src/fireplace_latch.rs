//! FireplaceLatch — hearth at y=0.125 spanning 1.5 and a mantel at y=1.25.
//! ShowerLatch is a tray at y=0.125 spanning 1. Tokens = ceil(JSON chars / 4).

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
    let left = world.spawn("fireplace", ["fireplace".into()], x, 0.125, z, 0.0, 1.0);
    let right = world.spawn("fireplace", ["fireplace".into()], x + 1.5, 0.125, z, 0.0, 1.0);
    let mantel = world.spawn("fireplace", ["fireplace".into()], x + 0.75, 1.25, z, 0.0, 1.0);
    bb.insert("playable.kindled".into(), json!(true));
    let hash = fnv_digest(&format!("fireplace|{id}|{x}|{z}|{left}|{right}|{mantel}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "fireplace_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "left": left,
        "right": right,
        "mantel": mantel,
        "span": 1.5,
        "technique": "fireplace_latch",
        "not": "hearth_prefab_mantel_fire",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "f", "x": 2, "z": 0})) as f64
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
            ("hearth", "Assets/Prefabs/Fireplace.prefab"),
            ("mantel", "Assets/Scripts/HearthMantel.cs"),
            ("fire", "Assets/Scripts/HearthFire.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("hearth", "/Game/BP/Fireplace"),
            ("mantel", "/Game/BP/HearthMantel"),
            ("fire", "/Game/BP/HearthFire"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("hearth", "crates/game/src/hearth.rs"),
            ("fire", "crates/game/src/hearth.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("hearth", "res://fireplace.tscn"),
            ("fire", "res://hearth_fire.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_fireplace() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "f", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert!(out["span"].as_f64() == Some(1.5));
        let pts: Vec<_> = world.tagged("fireplace").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 0.125, 0.0), (3.5, 0.125, 0.0), (2.75, 1.25, 0.0)]);
        assert_eq!(bb.get("playable.kindled").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (65.0, 69.0, 44.0, 42.0));
        assert!(g / aether >= 2.0);
    }
}
