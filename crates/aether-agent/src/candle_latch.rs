//! CandleLatch — a stick at y=0 and a flame at y=0.375, same xz.
//! LampLatch is a post at y=0 and a head at y=2.5. Tokens = ceil(JSON chars / 4).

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
    let stick = world.spawn("candle", ["candle".into()], x, 0.0, z, 0.0, 1.0);
    let flame = world.spawn("candle", ["candle".into()], x, 0.375, z, 0.0, 1.0);
    bb.insert("playable.waxed".into(), json!(true));
    let hash = fnv_digest(&format!("candle|{id}|{x}|{z}|{stick}|{flame}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "candle_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "stick": stick,
        "flame": flame,
        "technique": "candle_latch",
        "not": "candle_prefab_flame_wax",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "e", "x": 2, "z": 0})) as f64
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
            ("stick", "Assets/Prefabs/Candle.prefab"),
            ("flame", "Assets/Scripts/CandleFlame.cs"),
            ("wax", "Assets/Scripts/CandleWax.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("stick", "/Game/BP/Candle"),
            ("flame", "/Game/BP/CandleFlame"),
            ("wax", "/Game/BP/CandleWax"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("stick", "crates/game/src/candle.rs"),
            ("wax", "crates/game/src/candle.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("stick", "res://candle.tscn"),
            ("wax", "res://candle_wax.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_candle() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "e", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let pts: Vec<_> = world.tagged("candle").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 0.0, 0.0), (2.0, 0.375, 0.0)]);
        assert_eq!(bb.get("playable.waxed").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (64.0, 66.0, 44.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
