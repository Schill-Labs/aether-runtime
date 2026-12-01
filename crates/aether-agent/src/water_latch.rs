//! WaterLatch — one call fills from the first `water` (not a well + fill script + bottle).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub fn seal(world: &World, bb: &mut BTreeMap<String, Value>, id: &str) -> Result<Value, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("id required".into());
    }
    let source = world
        .tagged("water")
        .next()
        .map(|e| e.id)
        .ok_or_else(|| "water missing".to_string())?;
    bb.insert("playable.filled".into(), json!(true));
    let hash = fnv_digest(&format!("water|{id}|{source}"));
    let schema_tokens = estimate_tokens(&json!({"id": id}));
    Ok(json!({
        "ok": true,
        "water_hash": hash,
        "id": id,
        "source_id": source,
        "filled": true,
        "technique": "water_latch",
        "not": "well_fill_bottle",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "w"})) as f64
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
            ("well", "Assets/Prefabs/Well.prefab"),
            ("fill", "Assets/Scripts/Fill.cs"),
            ("bottle", "Assets/Scripts/Bottle.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("well", "/Game/BP/Well"),
            ("fill", "/Game/BP/Fill"),
            ("bottle", "/Game/BP/Bottle"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("well", "crates/game/src/water.rs"),
            ("fill", "crates/game/src/water.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("well", "res://well.tscn"),
            ("fill", "res://fill.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_from_water() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        assert!(seal(&world, &mut bb, "w").is_err());
        let source = world.spawn("pool", ["water".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        let out = seal(&world, &mut bb, "w").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 3);
        assert_eq!(out["source_id"], source);
        assert_eq!(out["filled"], true);
        assert_eq!(bb.get("playable.filled").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&world, &mut bb, "").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 3.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (62.0, 63.0, 43.0, 38.0));
        assert!(g / aether >= 2.0);
    }
}
