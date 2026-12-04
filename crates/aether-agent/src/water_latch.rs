//! WaterLatch — one call fills from the first `water` (not a well + fill script + bottle).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub fn seal(world: &World, bb: &mut BTreeMap<String, Value>, id: &str) -> Result<Value, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("id required".into());
    }
    let source = world
        .tagged("water")
        .next()
        .map(|e| e.id)
        .ok_or_else(|| "water missing".to_string())?;
    bb.insert("playable.filled".into(), json!(true));
    let hash = fnv_digest(&format!("water|{id}|{source}"));
    let schema_tokens = estimate_tokens(&json!({"id": id}));
    Ok(json!({
        "ok": true,
        "water_hash": hash,
        "id": id,
        "source_id": source,
        "filled": true,
        "technique": "water_latch",
        "not": "well_fill_bottle",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





