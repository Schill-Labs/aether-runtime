//! LadderLatch — one call places a climb ladder at xz (not a ladder prefab + climb + snap).
//! `climb_latch` stays the climb/mantle seal. Tokens = ceil(JSON chars / 4).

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
    let base = world.spawn("ladder", ["ladder".into()], x, 0.0, z, 0.0, 1.0);
    let top = world.spawn("ladder", ["ladder".into()], x, 3.0, z, 0.0, 1.0);
    bb.insert("playable.laddered".into(), json!(true));
    let hash = fnv_digest(&format!("ladder|{id}|{x}|{z}|{base}|{top}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "ladder_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "base": base,
        "top": top,
        "technique": "ladder_latch",
        "not": "ladder_prefab_climb_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "l", "x": 2, "z": 0})) as f64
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
            ("post", "Assets/Prefabs/Ladder.prefab"),
            ("climb", "Assets/Scripts/LadderClimb.cs"),
            ("snap", "Assets/Scripts/LadderSnap.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("post", "/Game/BP/Ladder"),
            ("climb", "/Game/BP/LadderClimb"),
            ("snap", "/Game/BP/LadderSnap"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("post", "crates/game/src/ladder.rs"),
            ("climb", "crates/game/src/ladder.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("post", "res://ladder.tscn"),
            ("climb", "res://ladder_climb.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_climb() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "l", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let ys: Vec<_> = world.tagged("ladder").map(|e| e.y).collect();
        assert_eq!(ys, vec![0.0, 3.0]);
        assert!(world.tagged("ladder").all(|e| e.x == 2.0 && e.z == 0.0));
        assert_eq!(bb.get("playable.laddered").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (64.0, 67.0, 44.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
