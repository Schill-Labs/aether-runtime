//! SwitchLatch — one-shot toggle a tagged prop (not a lamp prefab + toggle script + HUD).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct SwitchLatch {
    on: bool,
}

impl SwitchLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn flip(&mut self, world: &mut World, id: &str, tag: &str) -> Result<Value, String> {
        let id = id.trim();
        let tag = tag.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if tag.is_empty() || tag.len() > 16 || tag.contains(' ') || tag == "player" {
            return Err("tag required".into());
        }
        let ids: Vec<i32> = world.tagged(&tag).map(|e| e.id).collect();
        if ids.is_empty() {
            return Err("tag missing".into());
        }
        self.on = !self.on;
        let y = if self.on { 3.0 } else { 0.0 };
        for eid in &ids {
            if let Some(e) = world.get_mut(*eid) {
                e.y = y;
            }
        }
        let hash = fnv_digest(&format!("switch|{id}|{tag}|{}", self.on));
        let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag}));
        Ok(json!({
            "ok": true,
            "switch_hash": hash,
            "id": id,
            "tag": tag,
            "on": self.on,
            "y": y,
            "flipped": ids.len(),
            "technique": "switch_latch",
            "not": "lamp_prefab_toggle_hud",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }
}





