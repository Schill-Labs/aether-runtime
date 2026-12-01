//! ChopLatch — one call fells a tagged tree into a stump (not a tree prefab + chop + stump).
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
    let (tree, x, z) = world
        .tagged(&tag)
        .next()
        .map(|e| (e.id, e.x, e.z))
        .ok_or_else(|| "tree missing".to_string())?;
    if !world.remove(tree) {
        return Err("tree missing".into());
    }
    let stump = world.spawn("stump", ["stump".into()], x, 0.0, z, 0.0, 1.0);
    bb.insert("playable.chopped".into(), json!(tag));
    let hash = fnv_digest(&format!("chop|{id}|{tag}|{tree}|{stump}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag}));
    Ok(json!({
        "ok": true,
        "chop_hash": hash,
        "id": id,
        "tag": tag,
        "tree_id": tree,
        "stump_id": stump,
        "technique": "chop_latch",
        "not": "tree_prefab_chop_stump",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "k", "tag": "tree"})) as f64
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
            ("tree", "Assets/Prefabs/Tree.prefab"),
            ("chop", "Assets/Scripts/Chop.cs"),
            ("stump", "Assets/Scripts/Stump.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("tree", "/Game/BP/Tree"),
            ("chop", "/Game/BP/Chop"),
            ("stump", "/Game/BP/Stump"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("tree", "crates/game/src/chop.rs"),
            ("stump", "crates/game/src/chop.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("tree", "res://tree.tscn"),
            ("chop", "res://chop.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fells_to_a_stump() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let tree = world.spawn("tree", ["tree".into()], 4.0, 2.0, 1.0, 0.0, 1.0);
        let out = seal(&mut world, &mut bb, "k", "tree").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["tree_id"], tree);
        assert!(world.get(tree).is_none());
        let stump = world.tagged("stump").next().unwrap();
        assert_eq!(stump.x, 4.0);
        assert_eq!(stump.y, 0.0);
        assert_eq!(stump.z, 1.0);
        assert_eq!(bb.get("playable.chopped").and_then(|v| v.as_str()), Some("tree"));
        assert!(seal(&mut world, &mut bb, "k", "tree").is_err());
        assert!(seal(&mut world, &mut bb, "", "tree").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (61.0, 63.0, 43.0, 38.0));
        assert!(g / aether >= 2.0);
    }
}
