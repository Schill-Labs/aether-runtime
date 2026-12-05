//! NightstandLatch — top at y=0.625 and one drawer at y=0.375.
//! DresserLatch is three fronts at y=0.25, y=0.625, and y=1. Tokens = ceil(JSON chars / 4).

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
    let top = world.spawn("nightstand", ["nightstand".into()], x, 0.625, z, 0.0, 1.0);
    let drawer = world.spawn("nightstand", ["nightstand".into()], x, 0.375, z, 0.0, 1.0);
    bb.insert("playable.bedside".into(), json!(true));
    let hash = fnv_digest(&format!("nightstand|{id}|{x}|{z}|{top}|{drawer}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "nightstand_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "top": top,
        "drawer": drawer,
        "technique": "nightstand_latch",
        "not": "stand_prefab_drawer_lamp",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





