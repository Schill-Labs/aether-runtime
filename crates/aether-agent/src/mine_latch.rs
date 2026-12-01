//! MineLatch — one call pulls the first ore off the ground (not an ore prefab + extract + bag).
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
    tag: &str,
) -> Result<Value, String> {
    let id = id.trim();
    let tag = tag.trim().to_ascii_lowercase();
    if id.is_empty() {
        return Err("id required".into());
    }
    if tag.is_empty() || tag.len() > 16 || tag.contains(' ') || tag == "player" {
        return Err("tag required".into());
    }
    let ore = world
        .tagged(&tag)
        .next()
        .map(|e| e.id)
        .ok_or_else(|| "ore missing".to_string())?;
    if !world.remove(ore) {
        return Err("ore missing".into());
    }
    bb.insert("playable.mined".into(), json!(tag));
    let hash = fnv_digest(&format!("mine|{id}|{tag}|{ore}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag}));
    Ok(json!({
        "ok": true,
        "mine_hash": hash,
        "id": id,
        "tag": tag,
        "ore_id": ore,
        "technique": "mine_latch",
        "not": "ore_prefab_extract_bag",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "m", "tag": "ore"})) as f64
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
            ("ore", "Assets/Prefabs/Ore.prefab"),
            ("extract", "Assets/Scripts/Extract.cs"),
            ("bag", "Assets/Scripts/OreBag.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("ore", "/Game/BP/Ore"),
            ("extract", "/Game/BP/Extract"),
            ("bag", "/Game/BP/OreBag"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("ore", "crates/game/src/mine.rs"),
            ("bag", "crates/game/src/mine.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("ore", "res://ore.tscn"),
            ("extract", "res://extract.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulls_ore() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let ore = world.spawn("ore", ["ore".into()], 1.0, 0.0, 0.0, 0.0, 1.0);
        let out = seal(&mut world, &mut bb, "m", "ore").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["ore_id"], ore);
        assert!(world.get(ore).is_none());
        assert_eq!(bb.get("playable.mined").and_then(|v| v.as_str()), Some("ore"));
        assert!(seal(&mut world, &mut bb, "m", "ore").is_err());
        assert!(seal(&mut world, &mut bb, "", "ore").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (61.0, 65.0, 43.0, 39.0));
        assert!(g / aether >= 2.0);
    }
}
