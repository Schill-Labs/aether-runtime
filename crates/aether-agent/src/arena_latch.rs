//! ArenaLatch — one-shot out-of-bounds fail (not a bounds volume + kill script + HUD).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ArenaLatch {
    pub id: String,
    pub radius: f32,
    pub lost: bool,
    active: bool,
}

impl ArenaLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, id: &str, radius: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(4..=64).contains(&radius) {
            return Err("radius must be 4..=64".into());
        }
        self.id = id.to_string();
        self.radius = radius as f32;
        self.lost = false;
        self.active = true;
        let hash = fnv_digest(&format!("arena|{id}|{radius}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "radius": radius}));
        Ok(json!({
            "ok": true,
            "arena_hash": hash,
            "id": id,
            "radius": radius,
            "technique": "arena_latch",
            "not": "bounds_volume_kill_hud",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// Player outside the radius from the origin fails the run.
    pub fn tick(&mut self, world: &World) -> bool {
        if !self.active || self.lost {
            return self.lost;
        }
        let Some(player) = world.tagged("player").next() else {
            return false;
        };
        let d2 = player.x * player.x + player.z * player.z;
        if d2 > self.radius * self.radius {
            self.lost = true;
        }
        self.lost
    }
}





