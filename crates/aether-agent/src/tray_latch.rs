//! TrayLatch — a 1×0.5 serving tray at y=0.25.
//! PlateLatch is a 0.5×0.5 dish at y=0.125. Tokens = ceil(JSON chars / 4).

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
        || !(-64.0..=63.0).contains(&x)
        || !(-64.0..=63.5).contains(&z)
    {
        return Err("x and z required".into());
    }
    let mut corners = Vec::with_capacity(4);
    for (dx, dz) in [(0.0, 0.0), (1.0, 0.0), (0.0, 0.5), (1.0, 0.5)] {
        corners.push(world.spawn("tray", ["tray".into()], x + dx, 0.25, z + dz, 0.0, 1.0));
    }
    bb.insert("playable.carried".into(), json!(true));
    let hash = fnv_digest(&format!("tray|{id}|{x}|{z}|{corners:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "tray_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "corners": corners,
        "span": 1.0,
        "depth": 0.5,
        "technique": "tray_latch",
        "not": "tray_prefab_lip_carry",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





