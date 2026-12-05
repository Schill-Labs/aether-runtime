//! FishLatch — stay by `water` for N seconds to catch (not a rod + bobber + bite UI).
//! Leaving resets the timer. It does not pause.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const NEAR: f32 = 2.0;

#[derive(Debug, Default)]
pub struct FishLatch {
    active: bool,
    done: bool,
    water_id: i32,
    need: f32,
    have: f32,
}

impl FishLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, world: &World, id: &str, n: i64) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=9).contains(&n) {
            return Err("n must be 1..=9".into());
        }
        let water_id = world
            .tagged("water")
            .next()
            .map(|e| e.id)
            .ok_or_else(|| "water missing".to_string())?;
        self.water_id = water_id;
        self.need = n as f32;
        self.have = 0.0;
        self.active = true;
        self.done = false;
        let hash = fnv_digest(&format!("fish|{id}|{n}|{water_id}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "n": n}));
        Ok(json!({
            "ok": true,
            "fish_hash": hash,
            "id": id,
            "n": n,
            "water_id": water_id,
            "caught": false,
            "technique": "fish_latch",
            "not": "rod_bobber_bite_ui",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>, dt: f32) {
        if !self.active || self.done {
            return;
        }
        let (wx, wz) = match world.get(self.water_id) {
            Some(e) => (e.x, e.z),
            None => {
                self.active = false;
                return;
            }
        };
        let near = world.tagged("player").next().is_some_and(|p| {
            let dx = p.x - wx;
            let dz = p.z - wz;
            dx * dx + dz * dz <= NEAR * NEAR
        });
        if !near {
            self.have = 0.0;
            return;
        }
        self.have = (self.have + dt.max(0.0)).min(self.need);
        if self.have + 1e-4 < self.need {
            return;
        }
        self.done = true;
        if let Some(e) = world.get_mut(self.water_id) {
            e.tags.insert("caught".into());
        }
        bb.insert("playable.caught".into(), json!(true));
    }
}





