//! TimerLatch — one-shot countdown (not a timer script + HUD + game mode).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct TimerLatch {
    pub id: String,
    pub left: f32,
    pub done: bool,
    active: bool,
}

impl TimerLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, id: &str, secs: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=180).contains(&secs) {
            return Err("secs must be 1..=180".into());
        }
        self.id = id.to_string();
        self.left = secs as f32;
        self.done = false;
        self.active = true;
        let hash = fnv_digest(&format!("timer|{id}|{secs}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "secs": secs}));
        Ok(json!({
            "ok": true,
            "timer_hash": hash,
            "id": id,
            "secs": secs,
            "left": self.left,
            "done": false,
            "technique": "timer_latch",
            "not": "timer_script_hud_mode",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// Subtract sim dt. Returns whether the clock has hit zero.
    pub fn tick(&mut self, dt: f32) -> bool {
        if !self.active || self.done {
            return self.done;
        }
        self.left -= dt.max(0.0);
        if self.left <= 0.0 {
            self.left = 0.0;
            self.done = true;
        }
        self.done
    }
}





