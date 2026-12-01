//! BridgeLatch — one call places a span from xz to x+4 (not a bridge prefab + deck + nav).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=60.0).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let a = world.spawn("bridge", ["bridge".into()], x, 0.5, z, 0.0, 1.0);
    let b = world.spawn("bridge", ["bridge".into()], x + 4.0, 0.5, z, 0.0, 1.0);
    bb.insert("playable.bridged".into(), json!(true));
    let hash = fnv_digest(&format!("bridge|{id}|{x}|{z}|{a}|{b}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "bridge_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "span": 4.0,
        "end_a": a,
        "end_b": b,
        "technique": "bridge_latch",
        "not": "bridge_prefab_deck_nav",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "b", "x": 2, "z": 0})) as f64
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
            ("span", "Assets/Prefabs/Bridge.prefab"),
            ("deck", "Assets/Scripts/BridgeDeck.cs"),
            ("nav", "Assets/Scripts/BridgeNav.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("span", "/Game/BP/Bridge"),
            ("deck", "/Game/BP/BridgeDeck"),
            ("nav", "/Game/BP/BridgeNav"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("span", "crates/game/src/bridge.rs"),
            ("deck", "crates/game/src/bridge.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("span", "res://bridge.tscn"),
            ("deck", "res://bridge_deck.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_span() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "b", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["span"].as_f64(), Some(4.0));
        let ends: Vec<_> = world.tagged("bridge").map(|e| e.x).collect();
        assert_eq!(ends, vec![2.0, 6.0]);
        assert!(world.tagged("bridge").all(|e| e.y == 0.5 && e.z == 0.0));
        assert_eq!(bb.get("playable.bridged").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (63.0, 66.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
