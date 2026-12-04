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





