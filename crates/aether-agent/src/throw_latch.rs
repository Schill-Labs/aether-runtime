//! ThrowLatch — agent throw/lob seal (not UE Throw / Unity projectile panels).
//!
//! closes-parity: throwables · extends AimLatch / InvLatch / LootLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ThrowLatch {
    pub last_hash: Option<String>,
}

impl ThrowLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal throw: id + item_key + arc → hash.
    pub fn seal(&mut self, id: &str, item_key: &str, arc: &str) -> Result<Value, String> {
        let id = id.trim();
        let item_key = item_key.trim();
        let arc = arc.trim().to_ascii_lowercase();
        if id.is_empty() || item_key.is_empty() {
            return Err("id and item_key required".into());
        }
        if !matches!(arc.as_str(), "lob" | "flat" | "bounce" | "cook") {
            return Err("arc must be lob|flat|bounce|cook".into());
        }
        let payload = format!("throw|{id}|{item_key}|{arc}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "throw_hash": hash,
            "id": id,
            "item_key": item_key,
            "arc": arc,
            "technique": "throw_latch",
            "not": "ue_throw_unity_projectile_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut t = ThrowLatch::default();
        let out = t.seal("yard_nade", "item.grenade", "lob").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["arc"], "lob");
    }
}
