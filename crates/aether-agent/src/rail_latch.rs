//! RailLatch — one call places a handrail at y=1.5 from xz to x+2.
//! FenceLatch posts sit at y=0.5. Tokens = ceil(JSON chars / 4).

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
    let a = world.spawn("rail", ["rail".into()], x, 1.5, z, 0.0, 1.0);
    let b = world.spawn("rail", ["rail".into()], x + 2.0, 1.5, z, 0.0, 1.0);
    bb.insert("playable.railed".into(), json!(true));
    let hash = fnv_digest(&format!("rail|{id}|{x}|{z}|{a}|{b}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "rail_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "end_a": a,
        "end_b": b,
        "technique": "rail_latch",
        "not": "rail_prefab_post_hand",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





