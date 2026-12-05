//! StaminaLatch — one meter gates character drive (not a stamina component + drain + regen).
//! Holding a move key spends it. At zero the pawn stays put until the key is released.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct StaminaLatch {
    active: bool,
    left: f32,
    cap: f32,
}

impl StaminaLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn allows(&self) -> bool {
        !self.active || self.left > 1e-4
    }

    pub fn seal(&mut self, id: &str, n: i64) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=9).contains(&n) {
            return Err("n must be 1..=9".into());
        }
        self.cap = n as f32;
        self.left = self.cap;
        self.active = true;
        let hash = fnv_digest(&format!("stamina|{id}|{n}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "n": n}));
        Ok(json!({
            "ok": true,
            "stamina_hash": hash,
            "id": id,
            "n": n,
            "left": self.left,
            "technique": "stamina_latch",
            "not": "stamina_component_drain_regen",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// `drain` when a move key drove the pawn. `regen` when no move key is held.
    pub fn tick(&mut self, drain: bool, regen: bool, dt: f32) {
        if !self.active {
            return;
        }
        let dt = dt.max(0.0);
        if drain {
            self.left = (self.left - dt).max(0.0);
        } else if regen {
            self.left = (self.left + dt).min(self.cap);
        }
    }
}





