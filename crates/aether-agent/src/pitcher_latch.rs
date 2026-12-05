//! PitcherLatch — body at y=0.375, spout ahead at y=0.5, handle behind at y=0.5.
//! KettleLatch puts the spout lower and a lid on the body. Tokens = ceil(JSON chars / 4).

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
        || !(-63.75..=63.5).contains(&x)
        || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let body = world.spawn("pitcher", ["pitcher".into()], x, 0.375, z, 0.0, 1.0);
    let spout = world.spawn("pitcher", ["pitcher".into()], x + 0.375, 0.5, z, 0.0, 1.0);
    let handle = world.spawn("pitcher", ["pitcher".into()], x - 0.25, 0.5, z, 0.0, 1.0);
    bb.insert("playable.poured".into(), json!(true));
    let hash = fnv_digest(&format!("pitcher|{id}|{x}|{z}|{body}|{spout}|{handle}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "pitcher_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "body": body,
        "spout": spout,
        "handle": handle,
        "technique": "pitcher_latch",
        "not": "pitcher_prefab_spout_pour",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





