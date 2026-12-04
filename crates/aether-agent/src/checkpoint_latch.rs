//! CheckpointLatch — one-shot place the player (not a checkpoint prefab + trigger + restore).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

pub fn place(world: &mut World, id: &str, x: i32, z: i32) -> Result<Value, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("id required".into());
    }
    if !(-64..=64).contains(&x) || !(-64..=64).contains(&z) {
        return Err("x and z must be -64..=64".into());
    }
    let xf = x as f32;
    let zf = z as f32;
    let existing = world.tagged("player").next().map(|e| e.id);
    let (pid, spawned) = if let Some(pid) = existing {
        (pid, false)
    } else {
        (world.spawn("player", ["player".into()], xf, 0.0, zf, 0.0, 1.0), true)
    };
    if let Some(e) = world.get_mut(pid) {
        e.x = xf;
        e.y = 0.0;
        e.z = zf;
    }
    let hash = fnv_digest(&format!("checkpoint|{id}|{x}|{z}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "x": x, "z": z}));
    Ok(json!({
        "ok": true,
        "checkpoint_hash": hash,
        "id": id,
        "player_id": pid,
        "x": x,
        "z": z,
        "spawned": spawned,
        "technique": "checkpoint_latch",
        "not": "checkpoint_prefab_trigger_restore",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





