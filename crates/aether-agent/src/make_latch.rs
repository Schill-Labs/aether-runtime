//! MakeLatch — craft recipe `ax` by spending one `ore` (not a recipe asset + station + cost UI).
//! `craft_latch` on main is the hash seal. This one consumes the ore and spawns the item.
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
    recipe: &str,
) -> Result<Value, String> {
    let id = id.trim();
    let recipe = recipe.trim().to_ascii_lowercase();
    if id.is_empty() {
        return Err("id required".into());
    }
    if recipe != "ax" {
        return Err("recipe required".into());
    }
    let ore = world
        .tagged("ore")
        .next()
        .map(|e| e.id)
        .ok_or_else(|| "need ore".to_string())?;
    if !world.remove(ore) {
        return Err("need ore".into());
    }
    let made = world.spawn("ax", ["ax".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
    bb.insert("playable.crafted".into(), json!(recipe));
    let hash = fnv_digest(&format!("make|{id}|{recipe}|{made}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "recipe": recipe}));
    Ok(json!({
        "ok": true,
        "make_hash": hash,
        "id": id,
        "recipe": recipe,
        "item_id": made,
        "spent": ore,
        "technique": "make_latch",
        "not": "recipe_asset_station_cost_ui",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





