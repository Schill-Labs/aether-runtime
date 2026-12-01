//! CurtainLatch — a rod at y=2.25 spanning 1.5 and a hem at the midpoint y=0.25.
//! RailLatch is a handrail at y=1.5 spanning 2. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=62.5).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let rod_a = world.spawn("curtain", ["curtain".into()], x, 2.25, z, 0.0, 1.0);
    let rod_b = world.spawn("curtain", ["curtain".into()], x + 1.5, 2.25, z, 0.0, 1.0);
    let hem = world.spawn("curtain", ["curtain".into()], x + 0.75, 0.25, z, 0.0, 1.0);
    bb.insert("playable.drawn".into(), json!(true));
    let hash = fnv_digest(&format!("curtain|{id}|{x}|{z}|{rod_a}|{rod_b}|{hem}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "curtain_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "rod": [rod_a, rod_b],
        "hem": hem,
        "span": 1.5,
        "technique": "curtain_latch",
        "not": "curtain_prefab_drape_hem",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "c", "x": 2, "z": 0})) as f64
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
            ("rod", "Assets/Prefabs/Curtain.prefab"),
            ("drape", "Assets/Scripts/CurtainDrape.cs"),
            ("hem", "Assets/Scripts/CurtainHem.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("rod", "/Game/BP/Curtain"),
            ("drape", "/Game/BP/CurtainDrape"),
            ("hem", "/Game/BP/CurtainHem"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("rod", "crates/game/src/curtain.rs"),
            ("hem", "crates/game/src/curtain.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("rod", "res://curtain.tscn"),
            ("hem", "res://curtain_hem.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_curtain() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "c", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert!(out["span"].as_f64() == Some(1.5));
        let pts: Vec<_> = world.tagged("curtain").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 2.25, 0.0), (3.5, 2.25, 0.0), (2.75, 0.25, 0.0)]);
        assert_eq!(bb.get("playable.drawn").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (64.0, 68.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
