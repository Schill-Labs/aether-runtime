//! SwapLatch — exchange the player and a tagged decoy on xz (not a prefab + swap script + bind).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

pub fn seal(world: &mut World, id: &str, tag: &str) -> Result<Value, String> {
    let id = id.trim();
    let tag = tag.trim().to_ascii_lowercase();
    if id.is_empty() {
        return Err("id required".into());
    }
    if tag.is_empty() || tag.len() > 16 || tag.contains(' ') || tag == "player" {
        return Err("tag required".into());
    }
    let (decoy_id, dx, dz) = {
        let decoy = world
            .tagged(&tag)
            .next()
            .ok_or_else(|| "decoy missing".to_string())?;
        (decoy.id, decoy.x, decoy.z)
    };
    let (pid, px, pz) = {
        let player = world
            .tagged("player")
            .next()
            .ok_or_else(|| "player missing".to_string())?;
        if player.id == decoy_id {
            return Err("tag required".into());
        }
        (player.id, player.x, player.z)
    };
    world.get_mut(decoy_id).unwrap().x = px;
    world.get_mut(decoy_id).unwrap().z = pz;
    world.get_mut(pid).unwrap().x = dx;
    world.get_mut(pid).unwrap().z = dz;
    let hash = fnv_digest(&format!("swap|{id}|{tag}|{decoy_id}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag}));
    Ok(json!({
        "ok": true,
        "swap_hash": hash,
        "id": id,
        "tag": tag,
        "decoy_id": decoy_id,
        "technique": "swap_latch",
        "not": "decoy_prefab_swap_script",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





