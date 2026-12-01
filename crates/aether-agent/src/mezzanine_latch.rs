//! MezzanineLatch — one-shot mezzanine overlook seal (not UE/Unity CQB panels).
//! Scorecard tokens = `estimate_tokens` on the canonical 3-field call (JSON chars/4).
//! Competitor figures are literature/est multi-step panel loops, not a Unity bench.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct MezzanineLatch {
    pub last_hash: Option<String>,
}

/// Canonical call `{"id":"m1","span":"mid","rail":"pipe"}`.
pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "m1", "span": "mid", "rail": "pipe"})) as f64
}

/// Unity / Unreal / Bevy / Godot CQB-panel loops (literature/est tokens).
pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (640.0, 960.0, 420.0, 480.0)
}

impl MezzanineLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, id: &str, span: &str, rail: &str) -> Result<Value, String> {
        let id = id.trim();
        let span = span.trim().to_ascii_lowercase();
        let rail = rail.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(span.as_str(), "short" | "mid" | "long") {
            return Err("span must be short|mid|long".into());
        }
        if !matches!(rail.as_str(), "solid" | "pipe" | "open") {
            return Err("rail must be solid|pipe|open".into());
        }
        let payload = format!("mezzanine|{id}|{span}|{rail}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        let schema_tokens = estimate_tokens(&json!({"id": id, "span": span, "rail": rail}));
        Ok(json!({
            "ok": true,
            "mezzanine_hash": hash,
            "id": id,
            "span": span,
            "rail": rail,
            "technique": "mezzanine_latch",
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
        let mut b = MezzanineLatch::default();
        let out = b.seal("m1", "mid", "pipe").unwrap();
        assert_eq!(out["rail"], "pipe");
        assert_eq!(out["steps"], 1);
        assert_eq!(out["one_shot"], true);
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert_eq!(out["mezzanine_hash"].as_str().unwrap().len(), 8);
        let tokens = out["schema_tokens"].as_u64().unwrap() as f64;
        assert_eq!(tokens, schema_tokens());
        assert_eq!(tokens, 10.0);
        let (u, ue, bv, g) = literature_token_baselines();
        assert!(tokens < u.min(ue).min(bv).min(g));
        assert!(b.seal("", "mid", "pipe").is_err());
        assert!(b.seal("m1", "wide", "pipe").is_err());
        assert!(b.seal("m1", "mid", "glass").is_err());
    }
}
