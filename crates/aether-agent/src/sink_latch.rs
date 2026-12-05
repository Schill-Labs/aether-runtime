//! SinkLatch — rim at y=1 and bowl at y=0.75, same xz.
//! WorktopLatch is an L of points all at y=1. StoolLatch is y=0.75 and y=0.25.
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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=64.0).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let rim = world.spawn("sink", ["sink".into()], x, 1.0, z, 0.0, 1.0);
    let bowl = world.spawn("sink", ["sink".into()], x, 0.75, z, 0.0, 1.0);
    bb.insert("playable.sinked".into(), json!(true));
    let hash = fnv_digest(&format!("sink|{id}|{x}|{z}|{rim}|{bowl}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "sink_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "rim": rim,
        "bowl": bowl,
        "technique": "sink_latch",
        "not": "sink_prefab_tap_plumb",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





