//! HamperLatch — rim at y=0.5 spanning 0.5, basket floor at the midpoint y=0.125.
//! VaseLatch stacks a base and a lip on one point. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=63.5).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let left = world.spawn("hamper", ["hamper".into()], x, 0.5, z, 0.0, 1.0);
    let right = world.spawn("hamper", ["hamper".into()], x + 0.5, 0.5, z, 0.0, 1.0);
    let floor = world.spawn("hamper", ["hamper".into()], x + 0.25, 0.125, z, 0.0, 1.0);
    bb.insert("playable.heaped".into(), json!(true));
    let hash = fnv_digest(&format!("hamper|{id}|{x}|{z}|{left}|{right}|{floor}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "hamper_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "left": left,
        "right": right,
        "floor": floor,
        "span": 0.5,
        "technique": "hamper_latch",
        "not": "hamper_prefab_rim_load",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





