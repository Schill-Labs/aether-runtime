//! CurtainLatch — a rod at y=2.25 spanning 1.5 and a hem at the midpoint y=0.25.
//! RailLatch is a handrail at y=1.5 spanning 2. Tokens = ceil(JSON chars / 4).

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
    if !x.is_finite() || !z.is_finite() || !(-64.0..=62.5).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let rod_a = world.spawn("curtain", ["curtain".into()], x, 2.25, z, 0.0, 1.0);
    let rod_b = world.spawn("curtain", ["curtain".into()], x + 1.5, 2.25, z, 0.0, 1.0);
    let hem = world.spawn("curtain", ["curtain".into()], x + 0.75, 0.25, z, 0.0, 1.0);
    bb.insert("playable.drawn".into(), json!(true));
    let hash = fnv_digest(&format!("curtain|{id}|{x}|{z}|{rod_a}|{rod_b}|{hem}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "curtain_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "rod": [rod_a, rod_b],
        "hem": hem,
        "span": 1.5,
        "technique": "curtain_latch",
        "not": "curtain_prefab_drape_hem",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





