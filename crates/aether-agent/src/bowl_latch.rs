//! BowlLatch — rim at y=0.25 spanning 0.5 and a center dip at y=0.125.
//! PlateLatch is a flat 0.5 dish at y=0.125. Tokens = ceil(JSON chars / 4).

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
    let left = world.spawn("bowl", ["bowl".into()], x, 0.25, z, 0.0, 1.0);
    let right = world.spawn("bowl", ["bowl".into()], x + 0.5, 0.25, z, 0.0, 1.0);
    let dip = world.spawn("bowl", ["bowl".into()], x + 0.25, 0.125, z, 0.0, 1.0);
    bb.insert("playable.scooped".into(), json!(true));
    let hash = fnv_digest(&format!("bowl|{id}|{x}|{z}|{left}|{right}|{dip}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "bowl_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "left": left,
        "right": right,
        "dip": dip,
        "span": 0.5,
        "technique": "bowl_latch",
        "not": "bowl_prefab_dip_fill",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





