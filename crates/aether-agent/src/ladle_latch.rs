//! LadleLatch — a deep cup and a long rising grip.
//! SpoonLatch stops at y=0.5 over a 0.75 span. Tokens = ceil(JSON chars / 4).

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
        || !(-64.0..=62.75).contains(&x)
        || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let mut parts = Vec::with_capacity(3);
    for (dx, y) in [(0.0, 0.375), (0.5, 0.75), (1.25, 1.25)] {
        parts.push(world.spawn("ladle", ["ladle".into()], x + dx, y, z, 0.0, 1.0));
    }
    bb.insert("playable.ladled".into(), json!(true));
    let hash = fnv_digest(&format!("ladle|{id}|{x}|{z}|{parts:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "ladle_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "parts": parts,
        "span": 1.25,
        "technique": "ladle_latch",
        "not": "ladle_prefab_cup_dip",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





