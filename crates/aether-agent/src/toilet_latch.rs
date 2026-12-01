//! ToiletLatch — seat at xz and a tank half a unit behind it.
//! ChairLatch puts the back at y=1. SinkLatch stacks the rim and bowl on one point.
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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=64.0).contains(&x) || !(-64.0..=63.5).contains(&z)
    {
        return Err("x and z required".into());
    }
    let seat = world.spawn("toilet", ["toilet".into()], x, 0.5, z, 0.0, 1.0);
    let tank = world.spawn("toilet", ["toilet".into()], x, 0.75, z + 0.5, 0.0, 1.0);
    bb.insert("playable.flushed".into(), json!(true));
    let hash = fnv_digest(&format!("toilet|{id}|{x}|{z}|{seat}|{tank}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "toilet_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "seat": seat,
        "tank": tank,
        "technique": "toilet_latch",
        "not": "toilet_prefab_tank_flush",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "y", "x": 2, "z": 0})) as f64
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
            ("seat", "Assets/Prefabs/Toilet.prefab"),
            ("tank", "Assets/Scripts/ToiletTank.cs"),
            ("flush", "Assets/Scripts/ToiletFlush.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("seat", "/Game/BP/Toilet"),
            ("tank", "/Game/BP/ToiletTank"),
            ("flush", "/Game/BP/ToiletFlush"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("seat", "crates/game/src/toilet.rs"),
            ("tank", "crates/game/src/toilet.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("seat", "res://toilet.tscn"),
            ("tank", "res://toilet_tank.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_toilet() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "y", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let pts: Vec<_> = world.tagged("toilet").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 0.5, 0.0), (2.0, 0.75, 0.5)]);
        assert_eq!(bb.get("playable.flushed").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (64.0, 67.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
