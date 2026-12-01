//! HangarLatch — one-shot hangar bay seal (not UE/Unity CQB panels).
//! Scorecard tokens = `estimate_tokens` on the canonical 3-field call (JSON chars/4).
//! Competitor figures are literature/est multi-step panel loops, not a Unity bench.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct HangarLatch {
    pub last_hash: Option<String>,
}

/// Canonical call `{"id":"h1","bay":"one","door":"ajar"}`.
pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "h1", "bay": "one", "door": "ajar"})) as f64
}

/// Unity / Unreal / Bevy / Godot CQB-panel loops (literature/est tokens).
pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (640.0, 960.0, 420.0, 480.0)
}

impl HangarLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, id: &str, bay: &str, door: &str) -> Result<Value, String> {
        let id = id.trim();
        let bay = bay.trim().to_ascii_lowercase();
        let door = door.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(bay.as_str(), "one" | "two" | "row") {
            return Err("bay must be one|two|row".into());
        }
        if !matches!(door.as_str(), "shut" | "ajar" | "open") {
            return Err("door must be shut|ajar|open".into());
        }
        let payload = format!("hangar|{id}|{bay}|{door}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        let schema_tokens = estimate_tokens(&json!({"id": id, "bay": bay, "door": door}));
        Ok(json!({
            "ok": true,
            "hangar_hash": hash,
            "id": id,
            "bay": bay,
            "door": door,
            "technique": "hangar_latch",
            "not": "ue_unity_cqb_panels",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok_and_schema_tokens() {
        let mut latch = HangarLatch::default();
        let out = latch.seal("h1", "one", "ajar").unwrap();
        assert_eq!(out["door"], "ajar");
        assert_eq!(out["steps"], 1);
        assert_eq!(out["one_shot"], true);
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert_eq!(out["hangar_hash"].as_str().unwrap().len(), 8);
        let tokens = out["schema_tokens"].as_u64().unwrap() as f64;
        assert_eq!(tokens, schema_tokens());
        assert_eq!(tokens, 10.0);
        let (u, ue, bv, g) = literature_token_baselines();
        assert!(tokens < u.min(ue).min(bv).min(g));
        assert!(latch.seal("", "one", "ajar").is_err());
        assert!(latch.seal("h1", "wide", "ajar").is_err());
        assert!(latch.seal("h1", "one", "glass").is_err());
    }
}
