//! HintLatch — agent tutorial/hint seal (not UE Tutorial / Unity Onboarding panels).
//!
//! closes-parity: tutorials/hints · extends HudBind / QuestLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct HintLatch {
    pub last_hash: Option<String>,
}

impl HintLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a hint: id + text_key + trigger → hash.
    pub fn seal(&mut self, id: &str, text_key: &str, trigger: &str) -> Result<Value, String> {
        let id = id.trim();
        let text_key = text_key.trim();
        let trigger = trigger.trim().to_ascii_lowercase();
        if id.is_empty() || text_key.is_empty() {
            return Err("id and text_key required".into());
        }
        if !matches!(
            trigger.as_str(),
            "enter" | "pickup" | "fail" | "idle" | "manual"
        ) {
            return Err("trigger must be enter|pickup|fail|idle|manual".into());
        }
        let payload = format!("hint|{id}|{text_key}|{trigger}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "hint_hash": hash,
            "id": id,
            "text_key": text_key,
            "trigger": trigger,
            "technique": "hint_latch",
            "not": "ue_tutorial_unity_onboarding_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut h = HintLatch::default();
        let out = h.seal("move_hint", "ui.move", "enter").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["trigger"], "enter");
    }
}
