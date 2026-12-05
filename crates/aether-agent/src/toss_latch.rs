//! TossLatch — throw the `toss` prop to one xz point (not a throw script + aim + arc).
//! sim_step carries it at 8 units/sec, then sets playable.tossed.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const SPEED: f32 = 8.0;
const STOP: f32 = 0.4;

#[derive(Debug, Default)]
pub struct TossLatch {
    active: bool,
    done: bool,
    prop: i32,
    x: f32,
    z: f32,
}

impl TossLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(
        &mut self,
        world: &mut World,
        bb: &mut BTreeMap<String, Value>,
        id: &str,
        x: f32,
        z: f32,
    ) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !x.is_finite() || !z.is_finite() || !(-64.0..=64.0).contains(&x) || !(-64.0..=64.0).contains(&z)
        {
            return Err("x and z required".into());
        }
        let prop = world
            .tagged("toss")
            .next()
            .map(|e| e.id)
            .ok_or_else(|| "toss missing".to_string())?;
        self.prop = prop;
        self.x = x;
        self.z = z;
        self.active = true;
        self.done = false;
        self.fly(world, bb, 0.0);
        let hash = fnv_digest(&format!("toss|{id}|{x}|{z}|{prop}"));
        let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
            estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
        } else {
            estimate_tokens(&json!({"id": id, "x": x, "z": z}))
        };
        Ok(json!({
            "ok": true,
            "toss_hash": hash,
            "id": id,
            "x": x,
            "z": z,
            "prop_id": prop,
            "tossed": self.done,
            "technique": "toss_latch",
            "not": "throw_script_aim_arc",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>, dt: f32) {
        self.fly(world, bb, dt);
    }

    fn fly(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>, dt: f32) {
        if !self.active || self.done {
            return;
        }
        let arrived = {
            let Some(e) = world.get_mut(self.prop) else {
                self.active = false;
                return;
            };
            let dx = self.x - e.x;
            let dz = self.z - e.z;
            let dist = (dx * dx + dz * dz).sqrt();
            if dist <= STOP || dist < 1e-4 {
                e.x = self.x;
                e.z = self.z;
                true
            } else {
                let step = (SPEED * dt.max(0.0)).min(dist);
                e.x += dx / dist * step;
                e.z += dz / dist * step;
                dist - step <= STOP
            }
        };
        if arrived {
            if let Some(e) = world.get_mut(self.prop) {
                e.x = self.x;
                e.z = self.z;
            }
            self.done = true;
            bb.insert("playable.tossed".into(), json!(true));
        }
    }
}





