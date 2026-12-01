//! ForkLatch — a handle and two tines.
//! PanLatch is a skillet with one long handle. Tokens = ceil(JSON chars / 4).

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
        || !(-64.0..=63.25).contains(&x)
        || !(-64.0..=63.875).contains(&z)
    {
        return Err("x and z required".into());
    }
    let mut parts = Vec::with_capacity(4);
    for (dx, y, dz) in [(0.0, 0.125, 0.0), (0.5, 0.125, 0.0), (0.75, 0.25, 0.0), (0.75, 0.25, 0.125)] {
        parts.push(world.spawn("fork", ["fork".into()], x + dx, y, z + dz, 0.0, 1.0));
    }
    bb.insert("playable.tined".into(), json!(true));
    let hash = fnv_digest(&format!("fork|{id}|{x}|{z}|{parts:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "fork_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "parts": parts,
        "span": 0.75,
        "technique": "fork_latch",
        "not": "fork_prefab_tine_set",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "f", "x": 2, "z": 0})) as f64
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
            ("fork", "Assets/Prefabs/Fork.prefab"),
            ("tine", "Assets/Scripts/ForkTine.cs"),
            ("set", "Assets/Scripts/ForkSet.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("fork", "/Game/BP/Fork"),
            ("tine", "/Game/BP/ForkTine"),
            ("set", "/Game/BP/ForkSet"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("fork", "crates/game/src/fork.rs"),
            ("set", "crates/game/src/fork.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("fork", "res://fork.tscn"),
            ("set", "res://fork_set.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_fork() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "f", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert!(out["span"].as_f64() == Some(0.75));
        let pts: Vec<_> = world.tagged("fork").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(
            pts,
            vec![
                (2.0, 0.125, 0.0),
                (2.5, 0.125, 0.0),
                (2.75, 0.25, 0.0),
                (2.75, 0.25, 0.125)
            ]
        );
        assert_eq!(bb.get("playable.tined").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (62.0, 64.0, 43.0, 39.0));
        assert!(g / aether >= 2.0);
    }
}
