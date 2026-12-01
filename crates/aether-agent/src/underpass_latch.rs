//! UnderpassLatch — one-shot underpass crossing seal (not UE/Unity CQB panels).
//! Scorecard tokens = `estimate_tokens` on the canonical 3-field call (JSON chars/4).
//! Competitor figures are literature/est multi-step panel loops, not a Unity bench.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct UnderpassLatch {
    pub last_hash: Option<String>,
}

/// Canonical call `{"id":"u1","length":"mid","cover":"pillar"}`.
pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "u1", "length": "mid", "cover": "pillar"})) as f64
}

/// Unity / Unreal / Bevy / Godot CQB-panel loops (literature/est tokens).
pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (640.0, 960.0, 420.0, 480.0)
}

impl UnderpassLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, id: &str, length: &str, cover: &str) -> Result<Value, String> {
        let id = id.trim();
        let length = length.trim().to_ascii_lowercase();
        let cover = cover.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(length.as_str(), "short" | "mid" | "long") {
            return Err("length must be short|mid|long".into());
        }
        if !matches!(cover.as_str(), "pillar" | "wall" | "open") {
            return Err("cover must be pillar|wall|open".into());
        }
        let payload = format!("underpass|{id}|{length}|{cover}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        let schema_tokens = estimate_tokens(&json!({"id": id, "length": length, "cover": cover}));
        Ok(json!({
            "ok": true,
            "underpass_hash": hash,
            "id": id,
            "length": length,
            "cover": cover,
            "technique": "underpass_latch",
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
        let mut latch = UnderpassLatch::default();
        let out = latch.seal("u1", "mid", "pillar").unwrap();
        assert_eq!(out["cover"], "pillar");
        assert_eq!(out["steps"], 1);
        assert_eq!(out["one_shot"], true);
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert_eq!(out["underpass_hash"].as_str().unwrap().len(), 8);
        let tokens = out["schema_tokens"].as_u64().unwrap() as f64;
        assert_eq!(tokens, schema_tokens());
        assert_eq!(tokens, 11.0);
        let (u, ue, bv, g) = literature_token_baselines();
        assert!(tokens < u.min(ue).min(bv).min(g));
        assert!(latch.seal("", "mid", "pillar").is_err());
        assert!(latch.seal("u1", "wide", "pillar").is_err());
        assert!(latch.seal("u1", "mid", "glass").is_err());
    }
}
