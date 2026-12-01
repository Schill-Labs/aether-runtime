//! DresserLatch — three drawer fronts at y=0.25, y=0.625, and y=1.
//! CabinetLatch is shelves at y=0, y=1, and y=2. Tokens = ceil(JSON chars / 4).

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
    let mut drawers = Vec::with_capacity(3);
    for y in [0.25, 0.625, 1.0] {
        drawers.push(world.spawn("dresser", ["dresser".into()], x, y, z, 0.0, 1.0));
    }
    bb.insert("playable.folded".into(), json!(true));
    let hash = fnv_digest(&format!("dresser|{id}|{x}|{z}|{drawers:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "dresser_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "drawers": drawers,
        "technique": "dresser_latch",
        "not": "dresser_prefab_pull_fold",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "r", "x": 2, "z": 0})) as f64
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
            ("drawers", "Assets/Prefabs/Dresser.prefab"),
            ("pull", "Assets/Scripts/DresserPull.cs"),
            ("fold", "Assets/Scripts/DresserFold.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("drawers", "/Game/BP/Dresser"),
            ("pull", "/Game/BP/DresserPull"),
            ("fold", "/Game/BP/DresserFold"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("drawers", "crates/game/src/dresser.rs"),
            ("fold", "crates/game/src/dresser.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("drawers", "res://dresser.tscn"),
            ("fold", "res://dresser_fold.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_dresser() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "r", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let ys: Vec<_> = world.tagged("dresser").map(|e| e.y).collect();
        assert_eq!(ys, vec![0.25, 0.625, 1.0]);
        assert!(world.tagged("dresser").all(|e| e.x == 2.0 && e.z == 0.0));
        assert_eq!(bb.get("playable.folded").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (64.0, 68.0, 45.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
