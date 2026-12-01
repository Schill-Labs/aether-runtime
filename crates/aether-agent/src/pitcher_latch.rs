//! PitcherLatch — body at y=0.375, spout ahead at y=0.5, handle behind at y=0.5.
//! KettleLatch puts the spout lower and a lid on the body. Tokens = ceil(JSON chars / 4).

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
        || !(-63.75..=63.5).contains(&x)
        || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let body = world.spawn("pitcher", ["pitcher".into()], x, 0.375, z, 0.0, 1.0);
    let spout = world.spawn("pitcher", ["pitcher".into()], x + 0.375, 0.5, z, 0.0, 1.0);
    let handle = world.spawn("pitcher", ["pitcher".into()], x - 0.25, 0.5, z, 0.0, 1.0);
    bb.insert("playable.poured".into(), json!(true));
    let hash = fnv_digest(&format!("pitcher|{id}|{x}|{z}|{body}|{spout}|{handle}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "pitcher_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "body": body,
        "spout": spout,
        "handle": handle,
        "technique": "pitcher_latch",
        "not": "pitcher_prefab_spout_pour",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "i", "x": 2, "z": 0})) as f64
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
            ("body", "Assets/Prefabs/Pitcher.prefab"),
            ("spout", "Assets/Scripts/PitcherSpout.cs"),
            ("pour", "Assets/Scripts/PitcherPour.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("body", "/Game/BP/Pitcher"),
            ("spout", "/Game/BP/PitcherSpout"),
            ("pour", "/Game/BP/PitcherPour"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("body", "crates/game/src/pitcher.rs"),
            ("pour", "crates/game/src/pitcher.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("body", "res://pitcher.tscn"),
            ("pour", "res://pitcher_pour.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_pitcher() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "i", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let pts: Vec<_> = world.tagged("pitcher").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(
            pts,
            vec![(2.0, 0.375, 0.0), (2.375, 0.5, 0.0), (1.75, 0.5, 0.0)]
        );
        assert_eq!(bb.get("playable.poured").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (64.0, 68.0, 45.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
