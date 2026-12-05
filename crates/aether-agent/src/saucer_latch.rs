//! SaucerLatch — a 0.75 rim at y=0.25 and a center well.
//! PlateLatch is a 0.5×0.5 dish at y=0.125. Tokens = ceil(JSON chars / 4).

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
        || !(-64.0..=63.25).contains(&z)
    {
        return Err("x and z required".into());
    }
    let mut parts = Vec::with_capacity(5);
    for (dx, y, dz) in [
        (0.0, 0.25, 0.0),
        (0.75, 0.25, 0.0),
        (0.0, 0.25, 0.75),
        (0.75, 0.25, 0.75),
        (0.375, 0.125, 0.375),
    ] {
        parts.push(world.spawn("saucer", ["saucer".into()], x + dx, y, z + dz, 0.0, 1.0));
    }
    bb.insert("playable.welled".into(), json!(true));
    let hash = fnv_digest(&format!("saucer|{id}|{x}|{z}|{parts:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "saucer_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "parts": parts,
        "span": 0.75,
        "technique": "saucer_latch",
        "not": "saucer_prefab_well_rest",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





