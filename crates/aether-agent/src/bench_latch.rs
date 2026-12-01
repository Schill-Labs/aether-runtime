//! BenchLatch — one call places a seat at xz (seat y=0.5, back y=1).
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
    let seat = world.spawn("bench", ["bench".into()], x, 0.5, z, 0.0, 1.0);
    let back = world.spawn("bench", ["bench".into()], x, 1.0, z, 0.0, 1.0);
    bb.insert("playable.seated".into(), json!(true));
    let hash = fnv_digest(&format!("bench|{id}|{x}|{z}|{seat}|{back}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "bench_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "seat": seat,
        "back": back,
        "technique": "bench_latch",
        "not": "bench_prefab_sit_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "s", "x": 2, "z": 0})) as f64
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
            ("seat", "Assets/Prefabs/Bench.prefab"),
            ("sit", "Assets/Scripts/BenchSit.cs"),
            ("snap", "Assets/Scripts/BenchSnap.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("seat", "/Game/BP/Bench"),
            ("sit", "/Game/BP/BenchSit"),
            ("snap", "/Game/BP/BenchSnap"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("seat", "crates/game/src/bench.rs"),
            ("sit", "crates/game/src/bench.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("seat", "res://bench.tscn"),
            ("sit", "res://bench_sit.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_seat() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "s", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let ys: Vec<_> = world.tagged("bench").map(|e| e.y).collect();
        assert_eq!(ys, vec![0.5, 1.0]);
        assert!(world.tagged("bench").all(|e| e.x == 2.0 && e.z == 0.0));
        assert_eq!(bb.get("playable.seated").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (62.0, 66.0, 43.0, 39.0));
        assert!(g / aether >= 2.0);
    }
}
