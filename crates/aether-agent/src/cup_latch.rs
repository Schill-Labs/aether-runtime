//! CupLatch — bowl at y=0.125 and a handle a quarter unit to the side at y=0.25.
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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=63.75).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let bowl = world.spawn("cup", ["cup".into()], x, 0.125, z, 0.0, 1.0);
    let handle = world.spawn("cup", ["cup".into()], x + 0.25, 0.25, z, 0.0, 1.0);
    bb.insert("playable.sipped".into(), json!(true));
    let hash = fnv_digest(&format!("cup|{id}|{x}|{z}|{bowl}|{handle}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "cup_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "bowl": bowl,
        "handle": handle,
        "technique": "cup_latch",
        "not": "cup_prefab_handle_fill",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





