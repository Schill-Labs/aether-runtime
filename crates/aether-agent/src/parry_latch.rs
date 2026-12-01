//! ParryLatch — agent parry/block seal (not UE Parry / Unity block panels).
//!
//! closes-parity: parry/block · extends ComboLatch / CoverLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ParryLatch {
    pub last_hash: Option<String>,
}

impl ParryLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a parry: id + window_ms + result → hash.
    pub fn seal(&mut self, id: &str, window_ms: u32, result: &str) -> Result<Value, String> {
        let id = id.trim();
        let result = result.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if window_ms == 0 || window_ms > 2000 {
            return Err("window_ms must be 1..=2000".into());
        }
        if !matches!(result.as_str(), "parry" | "block" | "miss" | "punish") {
            return Err("result must be parry|block|miss|punish".into());
        }
        let payload = format!("parry|{id}|{window_ms}|{result}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "parry_hash": hash,
            "id": id,
            "window_ms": window_ms,
            "result": result,
            "technique": "parry_latch",
            "not": "ue_parry_unity_block_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut p = ParryLatch::default();
        let out = p.seal("yard_guard", 120, "parry").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["result"], "parry");
    }
}
