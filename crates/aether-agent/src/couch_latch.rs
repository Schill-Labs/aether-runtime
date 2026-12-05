//! CouchLatch — two seats two units apart and a back behind the middle.
//! ChairLatch is one seat with a back at the same x. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=62.0).contains(&x) || !(-64.0..=63.5).contains(&z)
    {
        return Err("x and z required".into());
    }
    let seat_a = world.spawn("couch", ["couch".into()], x, 0.5, z, 0.0, 1.0);
    let seat_b = world.spawn("couch", ["couch".into()], x + 2.0, 0.5, z, 0.0, 1.0);
    let back = world.spawn("couch", ["couch".into()], x + 1.0, 1.0, z + 0.5, 0.0, 1.0);
    bb.insert("playable.couched".into(), json!(true));
    let hash = fnv_digest(&format!("couch|{id}|{x}|{z}|{seat_a}|{seat_b}|{back}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "couch_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "seat_a": seat_a,
        "seat_b": seat_b,
        "back": back,
        "technique": "couch_latch",
        "not": "couch_prefab_back_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





