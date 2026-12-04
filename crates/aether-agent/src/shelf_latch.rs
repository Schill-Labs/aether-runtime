//! ShelfLatch — one call places a shelf board at y=1.25 from xz to x+1.
//! RailLatch is a handrail at y=1.5 spanning 2. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=63.0).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let a = world.spawn("shelf", ["shelf".into()], x, 1.25, z, 0.0, 1.0);
    let b = world.spawn("shelf", ["shelf".into()], x + 1.0, 1.25, z, 0.0, 1.0);
    bb.insert("playable.shelved".into(), json!(true));
    let hash = fnv_digest(&format!("shelf|{id}|{x}|{z}|{a}|{b}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "shelf_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "end_a": a,
        "end_b": b,
        "technique": "shelf_latch",
        "not": "shelf_prefab_snap_slot",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





