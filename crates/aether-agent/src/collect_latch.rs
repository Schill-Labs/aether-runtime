//! CollectLatch — one-shot pickup win (not a Unity trigger + score + UI loop).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.
//! shortcut: pickups spawn on a ring, author positions when a level tool exists.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

const RING: f32 = 4.0;
const RADIUS: f32 = 1.5;

#[derive(Debug, Default)]
pub struct CollectLatch {
    pub id: String,
    pub tag: String,
    pub need: u32,
    pub taken: u32,
    pub won: bool,
}

impl CollectLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, world: &mut World, id: &str, tag: &str, need: u32) -> Result<Value, String> {
        let id = id.trim();
        let tag = tag.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if tag.is_empty() || tag.len() > 16 || tag.contains(' ') {
            return Err("tag required".into());
        }
        if !(1..=8).contains(&need) {
            return Err("need must be 1..=8".into());
        }
        let have = world.tagged(&tag).count() as u32;
        let spawn_n = need.saturating_sub(have);
        for i in 0..spawn_n {
            let ang = (i as f32) / (need as f32) * std::f32::consts::TAU;
            world.spawn(
                tag.clone(),
                [tag.clone()],
                RING * ang.cos(),
                0.0,
                RING * ang.sin(),
                0.0,
                1.0,
            );
        }
        self.id = id.to_string();
        self.tag = tag.clone();
        self.need = need;
        self.taken = 0;
        self.won = false;
        let hash = fnv_digest(&format!("collect|{id}|{tag}|{need}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag, "need": need}));
        Ok(json!({
            "ok": true,
            "collect_hash": hash,
            "id": id,
            "tag": tag,
            "need": need,
            "spawned": spawn_n,
            "technique": "collect_latch",
            "not": "unity_trigger_score_ui",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// Pickup overlaps this step. Returns whether the rule is won.
    pub fn tick(&mut self, world: &mut World) -> bool {
        if self.need == 0 || self.won {
            return self.won;
        }
        let Some(player) = world.tagged("player").next() else {
            return false;
        };
        let (pid, px, py, pz) = (player.id, player.x, player.y, player.z);
        let r2 = RADIUS * RADIUS;
        let hits: Vec<i32> = world
            .tagged(&self.tag)
            .filter(|e| e.id != pid)
            .filter(|e| {
                let dx = e.x - px;
                let dy = e.y - py;
                let dz = e.z - pz;
                dx * dx + dy * dy + dz * dz <= r2
            })
            .map(|e| e.id)
            .collect();
        for id in hits {
            if self.taken >= self.need {
                break;
            }
            if world.remove(id) {
                self.taken = self.taken.saturating_add(1);
            }
        }
        if self.taken >= self.need {
            self.won = true;
        }
        self.won
    }
}





