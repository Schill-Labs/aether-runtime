//! PillarLatch — one call places a column at xz from y=0 to y=4.
//! Taller than LadderLatch (which stops at y=3). Tokens = ceil(JSON chars / 4).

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
    let base = world.spawn("pillar", ["pillar".into()], x, 0.0, z, 0.0, 1.0);
    let cap = world.spawn("pillar", ["pillar".into()], x, 4.0, z, 0.0, 1.0);
    bb.insert("playable.pillared".into(), json!(true));
    let hash = fnv_digest(&format!("pillar|{id}|{x}|{z}|{base}|{cap}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "pillar_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "base": base,
        "cap": cap,
        "technique": "pillar_latch",
        "not": "pillar_prefab_shaft_cap",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





