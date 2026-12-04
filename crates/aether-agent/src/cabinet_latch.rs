//! CabinetLatch — three stacked shelves at y=0, y=1, and y=2.
//! SignLatch is only y=0 and y=2. PillarLatch stops at y=4.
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
    let mut shelves = Vec::with_capacity(3);
    for y in [0.0, 1.0, 2.0] {
        shelves.push(world.spawn("cabinet", ["cabinet".into()], x, y, z, 0.0, 1.0));
    }
    bb.insert("playable.cabineted".into(), json!(true));
    let hash = fnv_digest(&format!("cabinet|{id}|{x}|{z}|{shelves:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "cabinet_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "shelves": shelves,
        "technique": "cabinet_latch",
        "not": "cabinet_prefab_door_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





