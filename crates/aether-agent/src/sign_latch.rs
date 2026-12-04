//! SignLatch — one call places a sign at xz (post y=0, board y=2).
//! LampLatch's head sits at y=2.5. Tokens = ceil(JSON chars / 4).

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
    let post = world.spawn("sign", ["sign".into()], x, 0.0, z, 0.0, 1.0);
    let board = world.spawn("sign", ["sign".into()], x, 2.0, z, 0.0, 1.0);
    bb.insert("playable.signed".into(), json!(true));
    let hash = fnv_digest(&format!("sign|{id}|{x}|{z}|{post}|{board}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "sign_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "post": post,
        "board": board,
        "technique": "sign_latch",
        "not": "sign_prefab_text_snap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





