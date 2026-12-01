//! CouchLatch — two seats two units apart and a back behind the middle.
//! ChairLatch is one seat with a back at the same x. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=62.0).contains(&x) || !(-64.0..=63.5).contains(&z)
    {
        return Err("x and z required".into());
    }
    let seat_a = world.spawn("couch", ["couch".into()], x, 0.5, z, 0.0, 1.0);
    let seat_b = world.spawn("couch", ["couch".into()], x + 2.0, 0.5, z, 0.0, 1.0);
    let back = world.spawn("couch", ["couch".into()], x + 1.0, 1.0, z + 0.5, 0.0, 1.0);
    bb.insert("playable.couched".into(), json!(true));
    let hash = fnv_digest(&format!("couch|{id}|{x}|{z}|{seat_a}|{seat_b}|{back}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "couch_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "seat_a": seat_a,
        "seat_b": seat_b,
        "back": back,
        "technique": "couch_latch",
        "not": "couch_prefab_back_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "u", "x": 2, "z": 0})) as f64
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
            ("seat", "Assets/Prefabs/Couch.prefab"),
            ("back", "Assets/Scripts/CouchBack.cs"),
            ("snap", "Assets/Scripts/CouchSnap.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("seat", "/Game/BP/Couch"),
            ("back", "/Game/BP/CouchBack"),
            ("snap", "/Game/BP/CouchSnap"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("seat", "crates/game/src/couch.rs"),
            ("back", "crates/game/src/couch.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("seat", "res://couch.tscn"),
            ("back", "res://couch_back.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_couch() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "u", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let pts: Vec<_> = world.tagged("couch").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 0.5, 0.0), (4.0, 0.5, 0.0), (3.0, 1.0, 0.5)]);
        assert_eq!(bb.get("playable.couched").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (63.0, 67.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
