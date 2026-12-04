//! FireplaceLatch — hearth at y=0.125 spanning 1.5 and a mantel at y=1.25.
//! ShowerLatch is a tray at y=0.125 spanning 1. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=62.5).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let left = world.spawn("fireplace", ["fireplace".into()], x, 0.125, z, 0.0, 1.0);
    let right = world.spawn("fireplace", ["fireplace".into()], x + 1.5, 0.125, z, 0.0, 1.0);
    let mantel = world.spawn("fireplace", ["fireplace".into()], x + 0.75, 1.25, z, 0.0, 1.0);
    bb.insert("playable.kindled".into(), json!(true));
    let hash = fnv_digest(&format!("fireplace|{id}|{x}|{z}|{left}|{right}|{mantel}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "fireplace_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "left": left,
        "right": right,
        "mantel": mantel,
        "span": 1.5,
        "technique": "fireplace_latch",
        "not": "hearth_prefab_mantel_fire",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





