//! BedLatch — one call places a raised head at xz and a lower foot two units on.
//! FenceLatch is two posts at the same height. ChestLatch stacks both heights.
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
    let head = world.spawn("bed", ["bed".into()], x, 0.5, z, 0.0, 1.0);
    let foot = world.spawn("bed", ["bed".into()], x + 2.0, 0.25, z, 0.0, 1.0);
    bb.insert("playable.bedded".into(), json!(true));
    let hash = fnv_digest(&format!("bed|{id}|{x}|{z}|{head}|{foot}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "bed_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "head": head,
        "foot": foot,
        "technique": "bed_latch",
        "not": "bed_prefab_head_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





