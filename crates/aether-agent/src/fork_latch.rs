//! ForkLatch — a handle and two tines.
//! PanLatch is a skillet with one long handle. Tokens = ceil(JSON chars / 4).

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
        || !(-64.0..=63.25).contains(&x)
        || !(-64.0..=63.875).contains(&z)
    {
        return Err("x and z required".into());
    }
    let mut parts = Vec::with_capacity(4);
    for (dx, y, dz) in [(0.0, 0.125, 0.0), (0.5, 0.125, 0.0), (0.75, 0.25, 0.0), (0.75, 0.25, 0.125)] {
        parts.push(world.spawn("fork", ["fork".into()], x + dx, y, z + dz, 0.0, 1.0));
    }
    bb.insert("playable.tined".into(), json!(true));
    let hash = fnv_digest(&format!("fork|{id}|{x}|{z}|{parts:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "fork_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "parts": parts,
        "span": 0.75,
        "technique": "fork_latch",
        "not": "fork_prefab_tine_set",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





