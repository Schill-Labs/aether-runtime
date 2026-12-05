//! VaseLatch — base at y=0.125 and a lip at y=0.75, same xz.
//! StoolLatch stacks a seat at y=0.75 and a foot ring at y=0.25. Tokens = ceil(JSON chars / 4).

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
    let base = world.spawn("vase", ["vase".into()], x, 0.125, z, 0.0, 1.0);
    let lip = world.spawn("vase", ["vase".into()], x, 0.75, z, 0.0, 1.0);
    bb.insert("playable.arranged".into(), json!(true));
    let hash = fnv_digest(&format!("vase|{id}|{x}|{z}|{base}|{lip}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "vase_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "base": base,
        "lip": lip,
        "technique": "vase_latch",
        "not": "vase_prefab_lip_stem",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





