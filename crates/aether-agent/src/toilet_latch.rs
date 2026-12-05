//! ToiletLatch — seat at xz and a tank half a unit behind it.
//! ChairLatch puts the back at y=1. SinkLatch stacks the rim and bowl on one point.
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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=64.0).contains(&x) || !(-64.0..=63.5).contains(&z)
    {
        return Err("x and z required".into());
    }
    let seat = world.spawn("toilet", ["toilet".into()], x, 0.5, z, 0.0, 1.0);
    let tank = world.spawn("toilet", ["toilet".into()], x, 0.75, z + 0.5, 0.0, 1.0);
    bb.insert("playable.flushed".into(), json!(true));
    let hash = fnv_digest(&format!("toilet|{id}|{x}|{z}|{seat}|{tank}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "toilet_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "seat": seat,
        "tank": tank,
        "technique": "toilet_latch",
        "not": "toilet_prefab_tank_flush",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





