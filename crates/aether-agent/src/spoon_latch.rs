//! SpoonLatch — a bowl and a rising handle.
//! ForkLatch keeps its handle low and splits into tines. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite()
        || !z.is_finite()
        || !(-64.0..=63.25).contains(&x)
        || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let mut parts = Vec::with_capacity(3);
    for (dx, y) in [(0.0, 0.125), (0.375, 0.25), (0.75, 0.5)] {
        parts.push(world.spawn("spoon", ["spoon".into()], x + dx, y, z, 0.0, 1.0));
    }
    bb.insert("playable.stirred".into(), json!(true));
    let hash = fnv_digest(&format!("spoon|{id}|{x}|{z}|{parts:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "spoon_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "parts": parts,
        "span": 0.75,
        "technique": "spoon_latch",
        "not": "spoon_prefab_bowl_stir",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





