//! KeyLatch — one-shot open a tagged gate (not a lock prefab + key item + door script).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

pub fn open(world: &mut World, id: &str, gate: &str) -> Result<Value, String> {
    let id = id.trim();
    let gate = gate.trim().to_ascii_lowercase();
    if id.is_empty() {
        return Err("id required".into());
    }
    if gate.is_empty() || gate.len() > 16 || gate.contains(' ') || gate == "player" {
        return Err("gate tag required".into());
    }
    let ids: Vec<i32> = world.tagged(&gate).map(|e| e.id).collect();
    if ids.is_empty() {
        return Err("gate missing".into());
    }
    for eid in &ids {
        world.remove(*eid);
    }
    let hash = fnv_digest(&format!("key|{id}|{gate}|{}", ids.len()));
    let schema_tokens = estimate_tokens(&json!({"id": id, "gate": gate}));
    Ok(json!({
        "ok": true,
        "key_hash": hash,
        "id": id,
        "gate": gate,
        "opened": ids.len(),
        "technique": "key_latch",
        "not": "lock_prefab_key_item_script",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "k1", "gate": "door"})) as f64
}

fn step(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps.iter().map(|(t, s)| estimate_tokens(&step(t, s))).sum::<u32>() as f64
}

pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("lock", "Assets/Prefabs/Door.prefab"),
            ("key", "Assets/Prefabs/Key.prefab"),
            ("script", "Assets/Scripts/DoorLock.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("lock", "/Game/BP/Door"),
            ("key", "/Game/BP/Key"),
            ("script", "/Game/BP/DoorLock"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("lock", "crates/game/src/door.rs"),
            ("key", "crates/game/src/door.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("lock", "res://door.tscn"),
            ("key", "res://key.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_tagged_gate() {
        let mut world = World::new();
        world.spawn("door", ["door".into()], 2.0, 0.0, 0.0, 0.0, 1.0);
        let out = open(&mut world, "k1", "door").unwrap();
        assert_eq!(out["opened"], 1);
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 7);
        assert!(world.tagged("door").next().is_none());
        assert!(open(&mut world, "k1", "door").is_err());
        assert!(open(&mut world, "", "door").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 7.0);
        assert_eq!((u, ue, b, g), (62.0, 64.0, 43.0, 38.0));
        assert!(g / aether >= 2.0);
    }
}
