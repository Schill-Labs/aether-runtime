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





