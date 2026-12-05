//! DryerLatch — body at y=0.5 and a side exhaust at y=1.125.
//! WasherLatch puts the porthole half a unit forward. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=63.5).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let body = world.spawn("dryer", ["dryer".into()], x, 0.5, z, 0.0, 1.0);
    let vent = world.spawn("dryer", ["dryer".into()], x + 0.5, 1.125, z, 0.0, 1.0);
    bb.insert("playable.tumbled".into(), json!(true));
    let hash = fnv_digest(&format!("dryer|{id}|{x}|{z}|{body}|{vent}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "dryer_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "body": body,
        "vent": vent,
        "technique": "dryer_latch",
        "not": "dryer_prefab_vent_tumble",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





