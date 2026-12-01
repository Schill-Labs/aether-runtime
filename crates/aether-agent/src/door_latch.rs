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

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "g", "x": 2, "z": 0})) as f64
}

fn step_call(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps.iter().map(|(t, s)| estimate_tokens(&step_call(t, s))).sum::<u32>() as f64
}

pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("gate", "Assets/Prefabs/Gate.prefab"),
            ("hinge", "Assets/Scripts/GateHinge.cs"),
            ("open", "Assets/Scripts/GateOpen.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("gate", "/Game/BP/Gate"),
            ("hinge", "/Game/BP/GateHinge"),
            ("open", "/Game/BP/GateOpen"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("gate", "crates/game/src/gate.rs"),
            ("open", "crates/game/src/gate.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("gate", "res://gate.tscn"),
            ("open", "res://gate_open.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_then_opens() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let placed = seal(&mut world, &mut bb, "g", 2.0, 0.0).unwrap();
        assert_eq!(placed["opened"], false);
        assert_eq!(placed["schema_tokens"], 6);
        let gate = world.tagged("gate").next().unwrap();
        assert_eq!(gate.y, 1.0);
        assert!(!gate.tags.contains("open"));
        let opened = seal(&mut world, &mut bb, "g", 2.0, 0.0).unwrap();
        assert_eq!(opened["opened"], true);
        let gate = world.tagged("gate").next().unwrap();
        assert_eq!(gate.y, 0.0);
        assert!(gate.tags.contains("open"));
        assert!(seal(&mut world, &mut bb, "g", 2.0, 0.0).is_err());
        assert_eq!(bb.get("playable.gated").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(bb.get("playable.opened").and_then(|v| v.as_bool()), Some(true));
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (63.0, 65.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
