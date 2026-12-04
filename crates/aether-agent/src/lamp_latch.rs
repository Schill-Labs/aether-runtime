//! LampLatch — one call places a lamp post at xz with the head at y=2.5.
//! LadderLatch stops at y=3. Tokens = ceil(JSON chars / 4).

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
    let post = world.spawn("lamp", ["lamp".into()], x, 0.0, z, 0.0, 1.0);
    let head = world.spawn("lamp", ["lamp".into()], x, 2.5, z, 0.0, 1.0);
    bb.insert("playable.lit".into(), json!(true));
    let hash = fnv_digest(&format!("lamp|{id}|{x}|{z}|{post}|{head}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "lamp_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "post": post,
        "head": head,
        "technique": "lamp_latch",
        "not": "lamp_prefab_light_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





