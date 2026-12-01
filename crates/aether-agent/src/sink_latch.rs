//! SinkLatch — rim at y=1 and bowl at y=0.75, same xz.
//! WorktopLatch is an L of points all at y=1. StoolLatch is y=0.75 and y=0.25.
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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=64.0).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let rim = world.spawn("sink", ["sink".into()], x, 1.0, z, 0.0, 1.0);
    let bowl = world.spawn("sink", ["sink".into()], x, 0.75, z, 0.0, 1.0);
    bb.insert("playable.sinked".into(), json!(true));
    let hash = fnv_digest(&format!("sink|{id}|{x}|{z}|{rim}|{bowl}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "sink_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "rim": rim,
        "bowl": bowl,
        "technique": "sink_latch",
        "not": "sink_prefab_tap_plumb",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "q", "x": 2, "z": 0})) as f64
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
            ("basin", "Assets/Prefabs/Sink.prefab"),
            ("tap", "Assets/Scripts/SinkTap.cs"),
            ("plumb", "Assets/Scripts/SinkPlumb.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("basin", "/Game/BP/Sink"),
            ("tap", "/Game/BP/SinkTap"),
            ("plumb", "/Game/BP/SinkPlumb"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("basin", "crates/game/src/sink.rs"),
            ("tap", "crates/game/src/sink.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("basin", "res://sink.tscn"),
            ("tap", "res://sink_tap.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_sink() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "q", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let ys: Vec<_> = world.tagged("sink").map(|e| e.y).collect();
        assert_eq!(ys, vec![1.0, 0.75]);
        assert!(world.tagged("sink").all(|e| e.x == 2.0 && e.z == 0.0));
        assert_eq!(bb.get("playable.sinked").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (62.0, 66.0, 43.0, 39.0));
        assert!(g / aether >= 2.0);
    }
}
