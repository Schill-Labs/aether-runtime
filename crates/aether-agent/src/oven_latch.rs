//! OvenLatch — box at y=0.5 and a vent at y=1.5, same xz.
//! BenchLatch stacks y=0.5 and y=1. RailLatch is a line at y=1.5.
//! Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=64.0).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let box_id = world.spawn("oven", ["oven".into()], x, 0.5, z, 0.0, 1.0);
    let vent = world.spawn("oven", ["oven".into()], x, 1.5, z, 0.0, 1.0);
    bb.insert("playable.heated".into(), json!(true));
    let hash = fnv_digest(&format!("oven|{id}|{x}|{z}|{box_id}|{vent}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "oven_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "box": box_id,
        "vent": vent,
        "technique": "oven_latch",
        "not": "oven_prefab_rack_heat",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





