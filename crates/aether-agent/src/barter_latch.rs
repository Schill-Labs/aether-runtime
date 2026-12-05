//! BarterLatch — spend one tagged item and receive another (not a give + take + trade UI).
//! `trade_latch` on main is the economy seal. {id, give, take} cannot fit in 6 tokens:
//! one-letter names are 8. Still well under the literature loops.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn tag_ok(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= 16 && !tag.contains(' ') && tag != "player"
}

pub fn seal(
    world: &mut World,
    bb: &mut BTreeMap<String, Value>,
    id: &str,
    give: &str,
    take: &str,
) -> Result<Value, String> {
    let id = id.trim();
    let give = give.trim().to_ascii_lowercase();
    let take = take.trim().to_ascii_lowercase();
    if id.is_empty() {
        return Err("id required".into());
    }
    if !tag_ok(&give) || !tag_ok(&take) || give == take {
        return Err("give and take required".into());
    }
    let (spent, x, z) = world
        .tagged(&give)
        .next()
        .map(|e| (e.id, e.x, e.z))
        .ok_or_else(|| "give missing".to_string())?;
    if !world.remove(spent) {
        return Err("give missing".into());
    }
    let got = world.spawn(&take, [take.clone()], x, 0.0, z, 0.0, 1.0);
    bb.insert("playable.traded".into(), json!({"give": give, "take": take}));
    let hash = fnv_digest(&format!("barter|{id}|{give}|{take}|{got}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "give": give, "take": take}));
    Ok(json!({
        "ok": true,
        "barter_hash": hash,
        "id": id,
        "give": give,
        "take": take,
        "spent": spent,
        "got": got,
        "technique": "barter_latch",
        "not": "give_take_trade_ui",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





