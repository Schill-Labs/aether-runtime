//! MarkLatch — agent mark/tag seal (not UE Mark / Unity tag panels).
//!
//! closes-parity: enemy mark/tag · extends PingLatch / LockLatch / RadarLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct MarkLatch {
    pub last_hash: Option<String>,
}

impl MarkLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a mark: id + target_key + style → hash.
    pub fn seal(&mut self, id: &str, target_key: &str, style: &str) -> Result<Value, String> {
        let id = id.trim();
        let target_key = target_key.trim();
        let style = style.trim().to_ascii_lowercase();
        if id.is_empty() || target_key.is_empty() {
            return Err("id and target_key required".into());
        }
        if !matches!(style.as_str(), "enemy" | "ally" | "loot" | "quest") {
            return Err("style must be enemy|ally|loot|quest".into());
        }
        let payload = format!("mark|{id}|{target_key}|{style}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "mark_hash": hash,
            "id": id,
            "target_key": target_key,
            "style": style,
            "technique": "mark_latch",
            "not": "ue_mark_unity_tag_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut m = MarkLatch::default();
        let out = m.seal("yard_tag", "npc.thief", "enemy").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["style"], "enemy");
    }
}
