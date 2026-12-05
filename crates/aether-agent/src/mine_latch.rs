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





