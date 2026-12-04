//! LifeLatch — one-shot health + hazard fail (not a health component + volume + UI loop).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.
//! shortcut: one HP per overlapping sim_step, add i-frames when combat is a system.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

const HAZARD_X: f32 = 6.0;
const RADIUS: f32 = 1.5;

#[derive(Debug, Default)]
pub struct LifeLatch {
    pub id: String,
    pub hurt: String,
    pub hp: i32,
    pub max_hp: i32,
    pub lost: bool,
}

impl LifeLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, world: &mut World, id: &str, hp: i32, hurt: &str) -> Result<Value, String> {
        let id = id.trim();
        let hurt = hurt.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if hurt.is_empty() || hurt.len() > 16 || hurt.contains(' ') {
            return Err("hurt tag required".into());
        }
        if !(1..=20).contains(&hp) {
            return Err("hp must be 1..=20".into());
        }
        let spawned = if world.tagged(&hurt).next().is_none() {
            world.spawn(hurt.clone(), [hurt.clone()], HAZARD_X, 0.0, 0.0, 0.0, 1.0);
            1
        } else {
            0
        };
        self.id = id.to_string();
        self.hurt = hurt.clone();
        self.hp = hp;
        self.max_hp = hp;
        self.lost = false;
        let hash = fnv_digest(&format!("life|{id}|{hp}|{hurt}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "hp": hp, "hurt": hurt}));
        Ok(json!({
            "ok": true,
            "life_hash": hash,
            "id": id,
            "hp": hp,
            "hurt": hurt,
            "spawned": spawned,
            "technique": "life_latch",
            "not": "health_component_damage_ui",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// Hazard overlap this step. Returns whether the player has failed.
    pub fn tick(&mut self, world: &World) -> bool {
        if self.max_hp == 0 || self.lost {
            return self.lost;
        }
        let Some(player) = world.tagged("player").next() else {
            return false;
        };
        let (px, py, pz) = (player.x, player.y, player.z);
        let r2 = RADIUS * RADIUS;
        let hit = world.tagged(&self.hurt).any(|e| {
            let dx = e.x - px;
            let dy = e.y - py;
            let dz = e.z - pz;
            dx * dx + dy * dy + dz * dz <= r2
        });
        if hit {
            self.hp -= 1;
            if self.hp <= 0 {
                self.hp = 0;
                self.lost = true;
            }
        }
        self.lost
    }
}





