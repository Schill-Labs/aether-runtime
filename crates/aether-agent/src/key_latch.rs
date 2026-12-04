//! KeyLatch — one-shot open a tagged gate (not a lock prefab + key item + door script).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

pub fn open(world: &mut World, id: &str, gate: &str) -> Result<Value, String> {
    let id = id.trim();
    let gate = gate.trim().to_ascii_lowercase();
    if id.is_empty() {
        return Err("id required".into());
    }
    if gate.is_empty() || gate.len() > 16 || gate.contains(' ') || gate == "player" {
        return Err("gate tag required".into());
    }
    let ids: Vec<i32> = world.tagged(&gate).map(|e| e.id).collect();
    if ids.is_empty() {
        return Err("gate missing".into());
    }
    for eid in &ids {
        world.remove(*eid);
    }
    let hash = fnv_digest(&format!("key|{id}|{gate}|{}", ids.len()));
    let schema_tokens = estimate_tokens(&json!({"id": id, "gate": gate}));
    Ok(json!({
        "ok": true,
        "key_hash": hash,
        "id": id,
        "gate": gate,
        "opened": ids.len(),
        "technique": "key_latch",
        "not": "lock_prefab_key_item_script",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





