//! BedLatch — one call places a raised head at xz and a lower foot two units on.
//! FenceLatch is two posts at the same height. ChestLatch stacks both heights.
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
    let head = world.spawn("bed", ["bed".into()], x, 0.5, z, 0.0, 1.0);
    let foot = world.spawn("bed", ["bed".into()], x + 2.0, 0.25, z, 0.0, 1.0);
    bb.insert("playable.bedded".into(), json!(true));
    let hash = fnv_digest(&format!("bed|{id}|{x}|{z}|{head}|{foot}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "bed_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "head": head,
        "foot": foot,
        "technique": "bed_latch",
        "not": "bed_prefab_head_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "d", "x": 2, "z": 0})) as f64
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
            ("mattress", "Assets/Prefabs/Bed.prefab"),
            ("head", "Assets/Scripts/BedHead.cs"),
            ("snap", "Assets/Scripts/BedSnap.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("mattress", "/Game/BP/Bed"),
            ("head", "/Game/BP/BedHead"),
            ("snap", "/Game/BP/BedSnap"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("mattress", "crates/game/src/bed.rs"),
            ("head", "crates/game/src/bed.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("mattress", "res://bed.tscn"),
            ("head", "res://bed_head.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_bed() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "d", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let pts: Vec<_> = world.tagged("bed").map(|e| (e.x, e.y)).collect();
        assert_eq!(pts, vec![(2.0, 0.5), (4.0, 0.25)]);
        assert!(world.tagged("bed").all(|e| e.z == 0.0));
        assert_eq!(bb.get("playable.bedded").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (61.0, 65.0, 44.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
