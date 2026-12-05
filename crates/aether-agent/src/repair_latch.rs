//! RepairLatch — one call restores a tagged prop to full scale (not a repair script + mesh + cost).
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
    let target = world
        .tagged(&tag)
        .next()
        .map(|e| e.id)
        .ok_or_else(|| "target missing".to_string())?;
    let e = world.get_mut(target).ok_or_else(|| "target missing".to_string())?;
    e.scale = 1.0;
    e.tags.insert("repaired".into());
    bb.insert("playable.repaired".into(), json!(tag));
    let hash = fnv_digest(&format!("repair|{id}|{tag}|{target}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag}));
    Ok(json!({
        "ok": true,
        "repair_hash": hash,
        "id": id,
        "tag": tag,
        "target_id": target,
        "scale": 1.0,
        "technique": "repair_latch",
        "not": "repair_script_mesh_cost",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





