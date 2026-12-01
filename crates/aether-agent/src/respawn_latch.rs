//! RespawnLatch — one-shot lives + spawn (not a spawn point + lives UI + respawn script).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct RespawnLatch {
    pub id: String,
    pub lives: u32,
    pub lost: bool,
    active: bool,
}

impl RespawnLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, world: &mut World, id: &str, lives: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=9).contains(&lives) {
            return Err("lives must be 1..=9".into());
        }
        let spawned = spawn_player(world);
        self.id = id.to_string();
        self.lives = lives;
        self.lost = false;
        self.active = true;
        let hash = fnv_digest(&format!("respawn|{id}|{lives}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "lives": lives}));
        Ok(json!({
            "ok": true,
            "respawn_hash": hash,
            "id": id,
            "lives": lives,
            "spawned": spawned,
            "technique": "respawn_latch",
            "not": "spawn_point_lives_ui",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// Missing player spends a life and returns, or fails when none remain.
    pub fn tick(&mut self, world: &mut World) -> bool {
        if !self.active || self.lost {
            return self.lost;
        }
        if world.tagged("player").next().is_some() {
            return false;
        }
        if self.lives > 0 {
            spawn_player(world);
            self.lives -= 1;
            return false;
        }
        self.lost = true;
        true
    }
}

fn spawn_player(world: &mut World) -> bool {
    if world.tagged("player").next().is_some() {
        return false;
    }
    world.spawn("player", ["player".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
    true
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "r1", "lives": 3})) as f64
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
            ("spawn", "Assets/Scripts/SpawnPoint.cs"),
            ("lives", "Assets/Scripts/Lives.cs"),
            ("respawn", "Assets/Scripts/Respawn.cs"),
            ("hud", "Assets/UI/Lives.prefab"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("spawn", "/Game/BP/Spawn"),
            ("lives", "/Game/BP/Lives"),
            ("respawn", "/Game/BP/Respawn"),
            ("widget", "/Game/UI/Lives"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("spawn", "crates/game/src/respawn.rs"),
            ("lives", "crates/game/src/respawn.rs"),
            ("ui", "crates/game/src/respawn.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("spawn", "res://spawn.gd"),
            ("lives", "res://lives.gd"),
            ("hud", "res://ui/lives.tscn"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spends_life_then_fails() {
        let mut world = World::new();
        let mut latch = RespawnLatch::default();
        let out = latch.seal(&mut world, "r1", 1).unwrap();
        assert_eq!(out["spawned"], true);
        assert_eq!(out["steps"], 1);
        let ids: Vec<i32> = world.tagged("player").map(|e| e.id).collect();
        for id in ids {
            world.remove(id);
        }
        assert!(!latch.tick(&mut world));
        assert_eq!(latch.lives, 0);
        assert!(world.tagged("player").next().is_some());
        let ids: Vec<i32> = world.tagged("player").map(|e| e.id).collect();
        for id in ids {
            world.remove(id);
        }
        assert!(latch.tick(&mut world));
        assert!(latch.seal(&mut world, "", 1).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert_eq!((u, ue, b, g), (76.0, 79.0, 60.0, 53.0));
        assert!(g / aether >= 2.0);
    }
}
