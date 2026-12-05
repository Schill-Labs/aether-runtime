//! PaintingLatch — a 0.5×0.5 canvas whose bottom edge is y=1.5.
//! RugLatch is a flat 1×1 at y=0.125. Tokens = ceil(JSON chars / 4).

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
    let mut corners = Vec::with_capacity(4);
    for (dx, y) in [(0.0, 1.5), (0.5, 1.5), (0.0, 2.0), (0.5, 2.0)] {
        corners.push(world.spawn("painting", ["painting".into()], x + dx, y, z, 0.0, 1.0));
    }
    bb.insert("playable.framed".into(), json!(true));
    let hash = fnv_digest(&format!("painting|{id}|{x}|{z}|{corners:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "painting_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "corners": corners,
        "span": 0.5,
        "technique": "painting_latch",
        "not": "painting_prefab_canvas_hang",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





