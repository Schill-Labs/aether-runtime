//! DigLatch — one call opens a hole at xz (not a dig script + hole mesh + nav dirty).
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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=64.0).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let hole = world.spawn("hole", ["hole".into()], x, -1.0, z, 0.0, 1.0);
    bb.insert("playable.dug".into(), json!(true));
    let hash = fnv_digest(&format!("dig|{id}|{x}|{z}|{hole}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "dig_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "hole_id": hole,
        "y": -1.0,
        "technique": "dig_latch",
        "not": "dig_script_hole_mesh_nav",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





