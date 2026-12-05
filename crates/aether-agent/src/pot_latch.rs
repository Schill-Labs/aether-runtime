//! PotLatch — base at y=0.125, rim at y=0.5, and a side lug at y=0.375.
//! PanLatch is a skillet and a long handle. Tokens = ceil(JSON chars / 4).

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
    let base = world.spawn("pot", ["pot".into()], x, 0.125, z, 0.0, 1.0);
    let rim = world.spawn("pot", ["pot".into()], x, 0.5, z, 0.0, 1.0);
    let lug = world.spawn("pot", ["pot".into()], x + 0.25, 0.375, z, 0.0, 1.0);
    bb.insert("playable.stewed".into(), json!(true));
    let hash = fnv_digest(&format!("pot|{id}|{x}|{z}|{base}|{rim}|{lug}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "pot_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "base": base,
        "rim": rim,
        "lug": lug,
        "technique": "pot_latch",
        "not": "pot_prefab_lug_stew",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





