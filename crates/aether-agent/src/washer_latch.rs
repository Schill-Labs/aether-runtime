//! WasherLatch — body at y=0.375 and a porthole half a unit forward at y=0.625.
//! OvenLatch stacks a box at y=0.5 and a vent at y=1.5. Tokens = ceil(JSON chars / 4).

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
    let body = world.spawn("washer", ["washer".into()], x, 0.375, z, 0.0, 1.0);
    let port = world.spawn("washer", ["washer".into()], x, 0.625, z + 0.5, 0.0, 1.0);
    bb.insert("playable.washed".into(), json!(true));
    let hash = fnv_digest(&format!("washer|{id}|{x}|{z}|{body}|{port}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "washer_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "body": body,
        "port": port,
        "technique": "washer_latch",
        "not": "washer_prefab_drum_spin",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





