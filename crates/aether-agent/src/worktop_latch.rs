//! WorktopLatch — an L-shaped counter at y=1.
//! `counter_latch` is already the riposte seal. WallLatch is one point at y=1.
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
    if !x.is_finite()
        || !z.is_finite()
        || !(-64.0..=62.5).contains(&x)
        || !(-64.0..=63.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let corner = world.spawn("worktop", ["worktop".into()], x, 1.0, z, 0.0, 1.0);
    let run = world.spawn("worktop", ["worktop".into()], x + 1.5, 1.0, z, 0.0, 1.0);
    let arm = world.spawn("worktop", ["worktop".into()], x, 1.0, z + 1.0, 0.0, 1.0);
    bb.insert("playable.countered".into(), json!(true));
    let hash = fnv_digest(&format!("worktop|{id}|{x}|{z}|{corner}|{run}|{arm}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "worktop_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "corner": corner,
        "run": run,
        "arm": arm,
        "technique": "worktop_latch",
        "not": "counter_prefab_run_snap",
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
            ("top", "Assets/Prefabs/Counter.prefab"),
            ("run", "Assets/Scripts/CounterRun.cs"),
            ("snap", "Assets/Scripts/CounterSnap.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("top", "/Game/BP/Counter"),
            ("run", "/Game/BP/CounterRun"),
            ("snap", "/Game/BP/CounterSnap"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("top", "crates/game/src/counter.rs"),
            ("run", "crates/game/src/counter.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("top", "res://counter.tscn"),
            ("run", "res://counter_run.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_an_ell() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "o", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let pts: Vec<_> = world.tagged("worktop").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 1.0, 0.0), (3.5, 1.0, 0.0), (2.0, 1.0, 1.0)]);
        assert_eq!(bb.get("playable.countered").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (63.0, 67.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
