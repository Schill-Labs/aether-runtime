//! BasketLatch — a rim at y=0.375 spanning 0.75 and a floor at the midpoint y=0.125.
//! HamperLatch is a rim at y=0.5 spanning 0.5. Tokens = ceil(JSON chars / 4).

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
    let left = world.spawn("basket", ["basket".into()], x, 0.375, z, 0.0, 1.0);
    let right = world.spawn("basket", ["basket".into()], x + 0.75, 0.375, z, 0.0, 1.0);
    let floor = world.spawn("basket", ["basket".into()], x + 0.375, 0.125, z, 0.0, 1.0);
    bb.insert("playable.gathered".into(), json!(true));
    let hash = fnv_digest(&format!("basket|{id}|{x}|{z}|{left}|{right}|{floor}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "basket_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "left": left,
        "right": right,
        "floor": floor,
        "span": 0.75,
        "technique": "basket_latch",
        "not": "basket_prefab_weave_fill",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





