//! RugLatch — a 1×1 pile at y=0.125.
//! FloorLatch is the same footprint at y=0. Tokens = ceil(JSON chars / 4).

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub fn seal(
    world: &mut World,
    bb: &mut BTreeMap<String, Value>,
    id: &str,
    x: f32,
    z: f32,
) -> Result<Value, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("id required".into());
    }
    if !x.is_finite() || !z.is_finite() || !(-64.0..=63.0).contains(&x) || !(-64.0..=63.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let mut corners = Vec::with_capacity(4);
    for (dx, dz) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        corners.push(world.spawn("rug", ["rug".into()], x + dx, 0.125, z + dz, 0.0, 1.0));
    }
    bb.insert("playable.spread".into(), json!(true));
    let hash = fnv_digest(&format!("rug|{id}|{x}|{z}|{corners:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "rug_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "corners": corners,
        "span": 1.0,
        "technique": "rug_latch",
        "not": "rug_prefab_edge_lay",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





