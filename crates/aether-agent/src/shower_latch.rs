//! ShowerLatch — tray corners at y=0.125 spanning 1, head at y=2.25.
//! LampLatch is a post at y=0 and a head at y=2.5. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=63.0).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let tray_a = world.spawn("shower", ["shower".into()], x, 0.125, z, 0.0, 1.0);
    let tray_b = world.spawn("shower", ["shower".into()], x + 1.0, 0.125, z, 0.0, 1.0);
    let head = world.spawn("shower", ["shower".into()], x + 0.5, 2.25, z, 0.0, 1.0);
    bb.insert("playable.rinsed".into(), json!(true));
    let hash = fnv_digest(&format!("shower|{id}|{x}|{z}|{tray_a}|{tray_b}|{head}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "shower_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "tray": [tray_a, tray_b],
        "head": head,
        "technique": "shower_latch",
        "not": "shower_prefab_head_spray",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





