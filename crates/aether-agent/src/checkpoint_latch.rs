//! CheckpointLatch — one-shot place the player (not a checkpoint prefab + trigger + restore).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

pub fn place(world: &mut World, id: &str, x: i32, z: i32) -> Result<Value, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("id required".into());
    }
    if !(-64..=64).contains(&x) || !(-64..=64).contains(&z) {
        return Err("x and z must be -64..=64".into());
    }
    let xf = x as f32;
    let zf = z as f32;
    let existing = world.tagged("player").next().map(|e| e.id);
    let (pid, spawned) = if let Some(pid) = existing {
        (pid, false)
    } else {
        (world.spawn("player", ["player".into()], xf, 0.0, zf, 0.0, 1.0), true)
    };
    if let Some(e) = world.get_mut(pid) {
        e.x = xf;
        e.y = 0.0;
        e.z = zf;
    }
    let hash = fnv_digest(&format!("checkpoint|{id}|{x}|{z}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "x": x, "z": z}));
    Ok(json!({
        "ok": true,
        "checkpoint_hash": hash,
        "id": id,
        "player_id": pid,
        "x": x,
        "z": z,
        "spawned": spawned,
        "technique": "checkpoint_latch",
        "not": "checkpoint_prefab_trigger_restore",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "k1", "x": 0, "z": 4})) as f64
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
            ("point", "Assets/Prefabs/Checkpoint.prefab"),
            ("trigger", "Assets/Scripts/Checkpoint.cs"),
            ("restore", "Assets/Scripts/Restore.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("point", "/Game/BP/Checkpoint"),
            ("overlap", "/Game/BP/Checkpoint"),
            ("restore", "/Game/BP/Restore"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("point", "crates/game/src/checkpoint.rs"),
            ("restore", "crates/game/src/checkpoint.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("point", "res://checkpoint.gd"),
            ("restore", "res://restore.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_player_to_point() {
        let mut world = World::new();
        world.spawn("player", ["player".into()], 9.0, 1.0, 9.0, 0.0, 1.0);
        let out = place(&mut world, "k1", 0, 4).unwrap();
        assert_eq!(out["spawned"], false);
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let p = world.tagged("player").next().unwrap();
        assert_eq!(p.z, 4.0);
        assert_eq!(p.x, 0.0);
        assert!(place(&mut world, "", 0, 4).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert_eq!((u, ue, b, g), (65.0, 69.0, 47.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
