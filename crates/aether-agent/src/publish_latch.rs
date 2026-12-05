//! PublishLatch — one-shot pack of the current playable (not a build/cook/upload).
//! Distinct from SparkPath, which boots from a prompt. This seals the world that is already up.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::{fnv_digest, world_hash};
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub fn publish_pack(
    world: &World,
    materials: &BTreeMap<i32, String>,
    id: &str,
    name: &str,
) -> Result<Value, String> {
    let id = id.trim();
    let name = name.trim();
    if id.is_empty() {
        return Err("id required".into());
    }
    if name.is_empty() || name.len() > 32 || name.contains(' ') {
        return Err("name required".into());
    }
    let (world_hash, entity_count) = world_hash(world, materials);
    let publish_hash = fnv_digest(&format!("publish|{id}|{name}|{world_hash}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "name": name}));
    Ok(json!({
        "ok": true,
        "publish_hash": publish_hash,
        "id": id,
        "name": name,
        "world_hash": world_hash,
        "entity_count": entity_count,
        "package": {
            "format": "aether.playable.v1",
            "name": name,
            "world_hash": world_hash,
            "publishable": true,
        },
        "technique": "publish_latch",
        "not": "build_cook_addressables_upload",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





