//! LockpickLatch — stay near a `lock` for N seconds to open it (not a lock prefab + pick script + pin UI).
//! Leaving pauses the timer. It does not reset.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const NEAR: f32 = 2.0;

#[derive(Debug, Default)]
pub struct LockpickLatch {
    active: bool,
    done: bool,
    lock_id: i32,
    need: f32,
    have: f32,
}

impl LockpickLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(
        &mut self,
        world: &World,
        id: &str,
        n: i64,
    ) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=9).contains(&n) {
            return Err("n must be 1..=9".into());
        }
        let lock_id = world
            .tagged("lock")
            .next()
            .map(|e| e.id)
            .ok_or_else(|| "lock missing".to_string())?;
        self.lock_id = lock_id;
        self.need = n as f32;
        self.have = 0.0;
        self.active = true;
        self.done = false;
        let hash = fnv_digest(&format!("lockpick|{id}|{n}|{lock_id}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "n": n}));
        Ok(json!({
            "ok": true,
            "lockpick_hash": hash,
            "id": id,
            "n": n,
            "lock_id": lock_id,
            "open": false,
            "technique": "lockpick_latch",
            "not": "lock_prefab_pick_pin_ui",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>, dt: f32) {
        if !self.active || self.done {
            return;
        }
        let (lx, lz) = match world.get(self.lock_id) {
            Some(e) => (e.x, e.z),
            None => {
                self.active = false;
                return;
            }
        };
        let Some(pid) = world.tagged("player").next().map(|e| e.id) else {
            return;
        };
        let (px, pz) = match world.get(pid) {
            Some(e) => (e.x, e.z),
            None => return,
        };
        let dx = px - lx;
        let dz = pz - lz;
        if dx * dx + dz * dz > NEAR * NEAR {
            return;
        }
        self.have = (self.have + dt.max(0.0)).min(self.need);
        if self.have + 1e-4 < self.need {
            return;
        }
        self.done = true;
        if let Some(e) = world.get_mut(self.lock_id) {
            e.tags.insert("open".into());
        }
        bb.insert("playable.unlocked".into(), json!(true));
    }
}





