//! GateLatch — agent progress gate seal (not UE Gate / Unity checkpoint panels).
//!
//! closes-parity: gates/checkpoints · extends QuestLatch / SaveLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct GateLatch {
    pub last_hash: Option<String>,
}

impl GateLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a gate: id + requires CSV + state → hash.
    pub fn seal(&mut self, id: &str, requires: &str, state: &str) -> Result<Value, String> {
        let id = id.trim();
        let requires = requires.trim();
        let state = state.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(state.as_str(), "locked" | "open" | "passed" | "failed") {
            return Err("state must be locked|open|passed|failed".into());
        }
        let payload = format!("gate|{id}|{requires}|{state}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "gate_hash": hash,
            "id": id,
            "state": state,
            "technique": "gate_latch",
            "not": "ue_gate_unity_checkpoint_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut g = GateLatch::default();
        let out = g.seal("yard_exit", "orb_collected", "locked").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["state"], "locked");
    }
}
