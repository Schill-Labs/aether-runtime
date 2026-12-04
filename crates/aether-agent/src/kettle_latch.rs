//! KettleLatch — body at y=0.25, spout a quarter unit aside at y=0.375, lid at y=0.5.
//! CupLatch is a bowl and a handle. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=63.75).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let body = world.spawn("kettle", ["kettle".into()], x, 0.25, z, 0.0, 1.0);
    let spout = world.spawn("kettle", ["kettle".into()], x + 0.25, 0.375, z, 0.0, 1.0);
    let lid = world.spawn("kettle", ["kettle".into()], x, 0.5, z, 0.0, 1.0);
    bb.insert("playable.boiled".into(), json!(true));
    let hash = fnv_digest(&format!("kettle|{id}|{x}|{z}|{body}|{spout}|{lid}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "kettle_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "body": body,
        "spout": spout,
        "lid": lid,
        "technique": "kettle_latch",
        "not": "kettle_prefab_spout_boil",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





