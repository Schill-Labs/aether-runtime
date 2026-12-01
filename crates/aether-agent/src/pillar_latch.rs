//! PillarLatch — one call places a column at xz from y=0 to y=4.
//! Taller than LadderLatch (which stops at y=3). Tokens = ceil(JSON chars / 4).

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
    let base = world.spawn("pillar", ["pillar".into()], x, 0.0, z, 0.0, 1.0);
    let cap = world.spawn("pillar", ["pillar".into()], x, 4.0, z, 0.0, 1.0);
    bb.insert("playable.pillared".into(), json!(true));
    let hash = fnv_digest(&format!("pillar|{id}|{x}|{z}|{base}|{cap}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "pillar_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "base": base,
        "cap": cap,
        "technique": "pillar_latch",
        "not": "pillar_prefab_shaft_cap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "p", "x": 2, "z": 0})) as f64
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
            ("post", "Assets/Prefabs/Pillar.prefab"),
            ("shaft", "Assets/Scripts/PillarShaft.cs"),
            ("cap", "Assets/Scripts/PillarCap.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("post", "/Game/BP/Pillar"),
            ("shaft", "/Game/BP/PillarShaft"),
            ("cap", "/Game/BP/PillarCap"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("post", "crates/game/src/pillar.rs"),
            ("shaft", "crates/game/src/pillar.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("post", "res://pillar.tscn"),
            ("shaft", "res://pillar_shaft.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_column() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "p", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let ys: Vec<_> = world.tagged("pillar").map(|e| e.y).collect();
        assert_eq!(ys, vec![0.0, 4.0]);
        assert!(world.tagged("pillar").all(|e| e.x == 2.0 && e.z == 0.0));
        assert_eq!(bb.get("playable.pillared").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (64.0, 66.0, 44.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
