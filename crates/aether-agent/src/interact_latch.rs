//! InteractLatch — agent use/interact seal (not UE Interact / Unity Use panels).
//!
//! closes-parity: world interact · extends QuestLatch / GateLatch / ShopLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct InteractLatch {
    pub last_hash: Option<String>,
}

impl InteractLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal interact: id + target_key + verb → hash.
    pub fn seal(&mut self, id: &str, target_key: &str, verb: &str) -> Result<Value, String> {
        let id = id.trim();
        let target_key = target_key.trim();
        let verb = verb.trim().to_ascii_lowercase();
        if id.is_empty() || target_key.is_empty() {
            return Err("id and target_key required".into());
        }
        if !matches!(
            verb.as_str(),
            "use" | "open" | "talk" | "pickup" | "hack"
        ) {
            return Err("verb must be use|open|talk|pickup|hack".into());
        }
        let payload = format!("interact|{id}|{target_key}|{verb}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "interact_hash": hash,
            "id": id,
            "target_key": target_key,
            "verb": verb,
            "technique": "interact_latch",
            "not": "ue_interact_unity_use_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut i = InteractLatch::default();
        let out = i.seal("yard_door", "prop.door", "open").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["verb"], "open");
    }
}
