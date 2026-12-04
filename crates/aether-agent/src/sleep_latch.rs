//! SleepLatch — rest N seconds, then playable.rested (not a bed + sleep script + fade).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct SleepLatch {
    active: bool,
    done: bool,
    left: f32,
}

impl SleepLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, n: i64) -> Result<Value, String> {
        if !(1..=9).contains(&n) {
            return Err("n must be 1..=9".into());
        }
        self.left = n as f32;
        self.active = true;
        self.done = false;
        let hash = fnv_digest(&format!("sleep|{n}"));
        let schema_tokens = estimate_tokens(&json!({"n": n}));
        Ok(json!({
            "ok": true,
            "sleep_hash": hash,
            "n": n,
            "left": self.left,
            "rested": false,
            "technique": "sleep_latch",
            "not": "bed_sleep_fade",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, bb: &mut BTreeMap<String, Value>, dt: f32) {
        if !self.active || self.done {
            return;
        }
        self.left = (self.left - dt.max(0.0)).max(0.0);
        if self.left > 1e-4 {
            return;
        }
        self.done = true;
        bb.insert("playable.rested".into(), json!(true));
    }
}





