//! WardrobeLatch — two doors at y=1 spanning 0.75 and a rail at y=1.75.
//! CabinetLatch is shelves at y=0, y=1, and y=2. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=63.25).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let left = world.spawn("wardrobe", ["wardrobe".into()], x, 1.0, z, 0.0, 1.0);
    let right = world.spawn("wardrobe", ["wardrobe".into()], x + 0.75, 1.0, z, 0.0, 1.0);
    let rail = world.spawn("wardrobe", ["wardrobe".into()], x + 0.375, 1.75, z, 0.0, 1.0);
    bb.insert("playable.hung".into(), json!(true));
    let hash = fnv_digest(&format!("wardrobe|{id}|{x}|{z}|{left}|{right}|{rail}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "wardrobe_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "left": left,
        "right": right,
        "rail": rail,
        "span": 0.75,
        "technique": "wardrobe_latch",
        "not": "wardrobe_prefab_door_rail",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





