//! DeskLatch — one call places a 2-unit work surface at y=0.75.
//! TableLatch is a 1×1 square of four corners at the same height.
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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=62.0).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let a = world.spawn("desk", ["desk".into()], x, 0.75, z, 0.0, 1.0);
    let b = world.spawn("desk", ["desk".into()], x + 2.0, 0.75, z, 0.0, 1.0);
    bb.insert("playable.desked".into(), json!(true));
    let hash = fnv_digest(&format!("desk|{id}|{x}|{z}|{a}|{b}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "desk_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "span": 2.0,
        "end_a": a,
        "end_b": b,
        "technique": "desk_latch",
        "not": "desk_prefab_hutch_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





