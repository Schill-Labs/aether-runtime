//! ChestLatch — one call places a storage chest at xz (base y=0.25, lid y=0.5).
//! A crate is a single box centered at y=0.5. Tokens = ceil(JSON chars / 4).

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
    let base = world.spawn("chest", ["chest".into()], x, 0.25, z, 0.0, 1.0);
    let lid = world.spawn("chest", ["chest".into()], x, 0.5, z, 0.0, 1.0);
    bb.insert("playable.stored".into(), json!(true));
    let hash = fnv_digest(&format!("chest|{id}|{x}|{z}|{base}|{lid}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "chest_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "base": base,
        "lid": lid,
        "technique": "chest_latch",
        "not": "chest_prefab_lid_store",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





