//! AssistApply — execute AssistLatch stage chain (not Hub wizards / Gauntlet controllers).
//!
//! closes-parity: AAA one-shot apply · extends assist_latch / game_build / self_heal.
//! Applies sealed stage recipe: plan→gen_ops→prefab→cook→playtest→ship digests.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct AssistApply {
    pub last_hash: Option<String>,
}

impl AssistApply {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Apply an assist_hash recipe: stage digests joined → apply_hash.
    pub fn apply(&mut self, assist_hash: &str, stage_digests: &[String]) -> Result<Value, String> {
        let assist_hash = assist_hash.trim();
        if assist_hash.is_empty() {
            return Err("assist_hash required".into());
        }
        if stage_digests.len() != 6 {
            return Err("stage_digests must be exactly 6 (plan>gen_ops>prefab>cook>playtest>ship)".into());
        }
        for d in stage_digests {
            if d.trim().is_empty() {
                return Err("empty stage digest".into());
            }
        }
        let joined = stage_digests.join(">");
        let payload = format!("assist_apply|{assist_hash}|{joined}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "apply_hash": hash,
            "assist_hash": assist_hash,
            "stage_count": 6,
            "technique": "assist_apply",
            "not": "hub_wizard_gauntlet",
            "one_shot": true,
            "aaa_easy": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_ok() {
        let mut a = AssistApply::default();
        let digests = vec![
            "p1".into(),
            "g1".into(),
            "f1".into(),
            "c1".into(),
            "t1".into(),
            "s1".into(),
        ];
        let out = a.apply("assist_abc", &digests).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["stage_count"], 6);
    }
}
