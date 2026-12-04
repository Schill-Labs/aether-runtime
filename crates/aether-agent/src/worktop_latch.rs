//! WorktopLatch — an L-shaped counter at y=1.
//! `counter_latch` is already the riposte seal. WallLatch is one point at y=1.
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
    if !x.is_finite()
        || !z.is_finite()
        || !(-64.0..=62.5).contains(&x)
        || !(-64.0..=63.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let corner = world.spawn("worktop", ["worktop".into()], x, 1.0, z, 0.0, 1.0);
    let run = world.spawn("worktop", ["worktop".into()], x + 1.5, 1.0, z, 0.0, 1.0);
    let arm = world.spawn("worktop", ["worktop".into()], x, 1.0, z + 1.0, 0.0, 1.0);
    bb.insert("playable.countered".into(), json!(true));
    let hash = fnv_digest(&format!("worktop|{id}|{x}|{z}|{corner}|{run}|{arm}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "worktop_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "corner": corner,
        "run": run,
        "arm": arm,
        "technique": "worktop_latch",
        "not": "counter_prefab_run_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





