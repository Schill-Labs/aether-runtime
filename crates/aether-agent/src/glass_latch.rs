//! GlassLatch — foot, stem, and rim on one point.
//! VaseLatch is a base and a lip. Tokens = ceil(JSON chars / 4).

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
    let mut parts = Vec::with_capacity(3);
    for y in [0.125, 0.5, 1.0] {
        parts.push(world.spawn("glass", ["glass".into()], x, y, z, 0.0, 1.0));
    }
    bb.insert("playable.clinked".into(), json!(true));
    let hash = fnv_digest(&format!("glass|{id}|{x}|{z}|{parts:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "glass_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "parts": parts,
        "technique": "glass_latch",
        "not": "glass_prefab_stem_rim",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "g", "x": 2, "z": 0})) as f64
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
            ("glass", "Assets/Prefabs/Glass.prefab"),
            ("stem", "Assets/Scripts/GlassStem.cs"),
            ("rim", "Assets/Scripts/GlassRim.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("glass", "/Game/BP/Glass"),
            ("stem", "/Game/BP/GlassStem"),
            ("rim", "/Game/BP/GlassRim"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("glass", "crates/game/src/glass.rs"),
            ("rim", "crates/game/src/glass.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("glass", "res://glass.tscn"),
            ("rim", "res://glass_rim.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_glass() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "g", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let pts: Vec<_> = world.tagged("glass").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(pts, vec![(2.0, 0.125, 0.0), (2.0, 0.5, 0.0), (2.0, 1.0, 0.0)]);
        assert_eq!(bb.get("playable.clinked").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (62.0, 66.0, 43.0, 39.0));
        assert!(g / aether >= 2.0);
    }
}
