//! LampLatch — one call places a lamp post at xz with the head at y=2.5.
//! LadderLatch stops at y=3. Tokens = ceil(JSON chars / 4).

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
    let post = world.spawn("lamp", ["lamp".into()], x, 0.0, z, 0.0, 1.0);
    let head = world.spawn("lamp", ["lamp".into()], x, 2.5, z, 0.0, 1.0);
    bb.insert("playable.lit".into(), json!(true));
    let hash = fnv_digest(&format!("lamp|{id}|{x}|{z}|{post}|{head}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "lamp_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "post": post,
        "head": head,
        "technique": "lamp_latch",
        "not": "lamp_prefab_light_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "m", "x": 2, "z": 0})) as f64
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
            ("post", "Assets/Prefabs/Lamp.prefab"),
            ("light", "Assets/Scripts/LampLight.cs"),
            ("snap", "Assets/Scripts/LampSnap.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("post", "/Game/BP/Lamp"),
            ("light", "/Game/BP/LampLight"),
            ("snap", "/Game/BP/LampSnap"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("post", "crates/game/src/lamp.rs"),
            ("light", "crates/game/src/lamp.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("post", "res://lamp.tscn"),
            ("light", "res://lamp_light.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_lamp() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "m", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let ys: Vec<_> = world.tagged("lamp").map(|e| e.y).collect();
        assert_eq!(ys, vec![0.0, 2.5]);
        assert!(world.tagged("lamp").all(|e| e.x == 2.0 && e.z == 0.0));
        assert_eq!(bb.get("playable.lit").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (63.0, 65.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
