//! BathtubLatch — rims at y=0.625 spanning 1.5, drain at the midpoint y=0.125.
//! FenceLatch is two posts at y=0.5 spanning 2. Tokens = ceil(JSON chars / 4).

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
    let near = world.spawn("bathtub", ["bathtub".into()], x, 0.625, z, 0.0, 1.0);
    let far = world.spawn("bathtub", ["bathtub".into()], x + 1.5, 0.625, z, 0.0, 1.0);
    let drain = world.spawn("bathtub", ["bathtub".into()], x + 0.75, 0.125, z, 0.0, 1.0);
    bb.insert("playable.bathed".into(), json!(true));
    let hash = fnv_digest(&format!("bathtub|{id}|{x}|{z}|{near}|{far}|{drain}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "bathtub_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "near": near,
        "far": far,
        "drain": drain,
        "span": 1.5,
        "technique": "bathtub_latch",
        "not": "tub_prefab_drain_fill",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





