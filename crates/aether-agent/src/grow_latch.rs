//! GrowLatch — one crop scales to 2 and becomes ripe (not a grow script + stage + harvest).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const RIPE: f32 = 2.0;

#[derive(Debug, Default)]
pub struct GrowLatch {
    id: i32,
    active: bool,
    ripe: bool,
}

impl GrowLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(
        &mut self,
        world: &mut World,
        bb: &mut BTreeMap<String, Value>,
        id: &str,
        tag: &str,
    ) -> Result<Value, String> {
        let id = id.trim();
        let tag = tag.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if tag.is_empty() || tag.len() > 16 || tag.contains(' ') || tag == "player" {
            return Err("tag required".into());
        }
        let crop_id = world
            .tagged(&tag)
            .next()
            .map(|e| e.id)
            .ok_or_else(|| "crop missing".to_string())?;
        self.id = crop_id;
        self.active = true;
        self.ripe = false;
        if world.get(crop_id).map(|e| e.scale).unwrap_or(0.0) >= RIPE - 1e-3 {
            self.mark(world, bb);
        }
        let hash = fnv_digest(&format!("grow|{id}|{tag}|{crop_id}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag}));
        Ok(json!({
            "ok": true,
            "grow_hash": hash,
            "id": id,
            "tag": tag,
            "crop_id": crop_id,
            "ripe": self.ripe,
            "technique": "grow_latch",
            "not": "grow_script_stage_harvest",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>, dt: f32) {
        if !self.active || self.ripe {
            return;
        }
        let grown = {
            let Some(e) = world.get_mut(self.id) else {
                self.active = false;
                return;
            };
            e.scale = (e.scale + dt.max(0.0)).min(RIPE);
            e.scale >= RIPE - 1e-3
        };
        if grown {
            self.mark(world, bb);
        }
    }

    fn mark(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>) {
        self.ripe = true;
        if let Some(e) = world.get_mut(self.id) {
            e.scale = RIPE;
            e.tags.insert("ripe".into());
        }
        bb.insert("playable.ripe".into(), json!(true));
    }
}





