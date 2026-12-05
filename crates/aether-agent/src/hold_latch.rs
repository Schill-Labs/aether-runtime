//! HoldLatch — stay inside a radius to win (not a zone prefab + timer script + HUD).
//! Leaving the disk resets the timer. Tokens = ceil(JSON chars / 4).
//! Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct HoldLatch {
    pub r: f32,
    pub need: f32,
    pub acc: f32,
    pub won: bool,
    active: bool,
}

impl HoldLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, id: &str, r: u32, secs: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=32).contains(&r) {
            return Err("r must be 1..=32".into());
        }
        if !(1..=30).contains(&secs) {
            return Err("secs must be 1..=30".into());
        }
        self.r = r as f32;
        self.need = secs as f32;
        self.acc = 0.0;
        self.won = false;
        self.active = true;
        let hash = fnv_digest(&format!("hold|{id}|{r}|{secs}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "r": r, "secs": secs}));
        Ok(json!({
            "ok": true,
            "hold_hash": hash,
            "id": id,
            "r": r,
            "secs": secs,
            "technique": "hold_latch",
            "not": "zone_prefab_timer_hud",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// Accumulate time only while the player is inside the disk around the origin.
    pub fn tick(&mut self, world: &World, dt: f32) -> bool {
        if !self.active || self.won {
            return self.won;
        }
        let inside = world.tagged("player").next().is_some_and(|p| {
            let d2 = p.x * p.x + p.z * p.z;
            d2 <= self.r * self.r
        });
        if inside {
            self.acc += dt.max(0.0);
            if self.acc >= self.need {
                self.won = true;
            }
        } else {
            self.acc = 0.0;
        }
        self.won
    }
}





