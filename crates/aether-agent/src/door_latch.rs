//! DoorLatch — place an openable gate, then the same xz opens it.
//! `gate_latch` is already the progress-gate seal, so this tool is `door_latch`.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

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
    let near = world
        .tagged("gate")
        .find(|e| (e.x - x).abs() < 0.75 && (e.z - z).abs() < 0.75)
        .map(|e| (e.id, e.tags.contains("open")));
    let (entity, opened) = if let Some((eid, already)) = near {
        if already {
            return Err("already open".into());
        }
        let e = world.get_mut(eid).ok_or("missing gate")?;
        e.y = 0.0;
        e.tags.insert("open".into());
        bb.insert("playable.opened".into(), json!(true));
        (eid, true)
    } else {
        let eid = world.spawn("gate", ["gate".into()], x, 1.0, z, 0.0, 1.0);
        bb.insert("playable.gated".into(), json!(true));
        (eid, false)
    };
    let hash = fnv_digest(&format!("door|{id}|{x}|{z}|{entity}|{opened}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "door_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "entity": entity,
        "opened": opened,
        "technique": "door_latch",
        "not": "gate_prefab_hinge_open",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}





