//! RampLatch — one call places a slope from xz up to x+2 (not a ramp prefab + slope + nav).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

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
    let foot = world.spawn("ramp", ["ramp".into()], x, 0.0, z, 0.0, 1.0);
    let head = world.spawn("ramp", ["ramp".into()], x + 2.0, 1.0, z, 0.0, 1.0);
    bb.insert("playable.ramped".into(), json!(true));
    let hash = fnv_digest(&format!("ramp|{id}|{x}|{z}|{foot}|{head}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "ramp_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "rise": 1.0,
        "foot": foot,
        "head": head,
        "technique": "ramp_latch",
        "not": "ramp_prefab_slope_nav",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





