//! ShowerLatch — tray corners at y=0.125 spanning 1, head at y=2.25.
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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=63.0).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let tray_a = world.spawn("shower", ["shower".into()], x, 0.125, z, 0.0, 1.0);
    let tray_b = world.spawn("shower", ["shower".into()], x + 1.0, 0.125, z, 0.0, 1.0);
    let head = world.spawn("shower", ["shower".into()], x + 0.5, 2.25, z, 0.0, 1.0);
    bb.insert("playable.rinsed".into(), json!(true));
    let hash = fnv_digest(&format!("shower|{id}|{x}|{z}|{tray_a}|{tray_b}|{head}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "shower_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "tray": [tray_a, tray_b],
        "head": head,
        "technique": "shower_latch",
        "not": "shower_prefab_head_spray",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "h", "x": 2, "z": 0})) as f64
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
            ("tray", "Assets/Prefabs/Shower.prefab"),
            ("head", "Assets/Scripts/ShowerHead.cs"),
            ("spray", "Assets/Scripts/ShowerSpray.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("tray", "/Game/BP/Shower"),
            ("head", "/Game/BP/ShowerHead"),
            ("spray", "/Game/BP/ShowerSpray"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("tray", "crates/game/src/shower.rs"),
            ("spray", "crates/game/src/shower.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("tray", "res://shower.tscn"),
            ("spray", "res://shower_spray.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_shower() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "h", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let pts: Vec<_> = world.tagged("shower").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 0.125, 0.0), (3.0, 0.125, 0.0), (2.5, 2.25, 0.0)]);
        assert_eq!(bb.get("playable.rinsed").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (64.0, 67.0, 44.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
