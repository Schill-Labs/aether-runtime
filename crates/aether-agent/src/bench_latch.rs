//! BenchLatch — one call places a seat at xz (seat y=0.5, back y=1).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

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
    let seat = world.spawn("bench", ["bench".into()], x, 0.5, z, 0.0, 1.0);
    let back = world.spawn("bench", ["bench".into()], x, 1.0, z, 0.0, 1.0);
    bb.insert("playable.seated".into(), json!(true));
    let hash = fnv_digest(&format!("bench|{id}|{x}|{z}|{seat}|{back}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "bench_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "seat": seat,
        "back": back,
        "technique": "bench_latch",
        "not": "bench_prefab_sit_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





