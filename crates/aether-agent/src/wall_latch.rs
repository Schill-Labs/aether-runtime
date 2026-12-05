//! WallLatch — one call places a wall at xz (not a wall prefab + snap + nav block).
//! `build_latch` on main is the modular place seal. This one spawns the wall.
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
    let wall = world.spawn("wall", ["wall".into()], x, 1.0, z, 0.0, 1.0);
    bb.insert("playable.built".into(), json!(true));
    let hash = fnv_digest(&format!("wall|{id}|{x}|{z}|{wall}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "wall_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "y": 1.0,
        "wall_id": wall,
        "technique": "wall_latch",
        "not": "wall_prefab_snap_nav",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





