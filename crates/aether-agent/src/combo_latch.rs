//! ComboLatch — agent combat combo seal (not UE Combo Graph / Unity combo panels).
//!
//! closes-parity: combat combos · extends AbilitySeal / DriveLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ComboLatch {
    pub last_hash: Option<String>,
}

impl ComboLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a combo: id + steps CSV + window_ms → hash.
    pub fn seal(&mut self, id: &str, steps: &str, window_ms: u32) -> Result<Value, String> {
        let id = id.trim();
        let steps = steps.trim();
        if id.is_empty() || steps.is_empty() {
            return Err("id and steps required".into());
        }
        if !(50..=5000).contains(&window_ms) {
            return Err("window_ms must be 50..=5000".into());
        }
        let payload = format!("combo|{id}|{steps}|{window_ms}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "combo_hash": hash,
            "id": id,
            "window_ms": window_ms,
            "technique": "combo_latch",
            "not": "ue_combo_graph_unity_combo_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut c = ComboLatch::default();
        let out = c.seal("light_3", "l,l,h", 400).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["window_ms"], 400);
    }
}
