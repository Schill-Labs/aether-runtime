//! TaaSeal — full-res 3×3 history clamp. Not a TAA volume panel.
//! Ceiling is measure-pending. No adapter sample is recorded in this draft.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"taps":9}"#;
pub const TAPS: u32 = 9;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
pub const BLEND: f64 = 0.1;
/// Above AoSeal 0.22 ms and BloomSeal 0.18 ms. Not a measured frame.
pub const RECORDED_MS: f64 = 1.50;
/// Pending ceiling stays at most 2 ms until a HighPerformance sample replaces it.
pub const PENDING_CAP_MS: f64 = 2.0;
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct TaaSeal {
    pub last_hash: Option<String>,
}

impl TaaSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, taps: u32) -> Result<Value, String> {
        if taps != TAPS {
            return Err("taps must be 9 (pending 3x3 sample)".into());
        }
        let hash = fnv_digest(&format!(
            "taa|taps={TAPS}|full=1|blend={BLEND}|ms={RECORDED_MS}|pending"
        ));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "taa_hash": hash,
            "taps": TAPS,
            "full_res": true,
            "blend": BLEND,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_ms": RECORDED_MS,
            "live": false,
            "source": "measure_pending",
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "steps": 1,
            "schema_tokens": schema_tokens(),
            "technique": "taa_seal",
            "not": "taa_panel",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_ceiling_slower_than_prior_gpu_seals() {
        assert_eq!(TAPS, 9);
        assert!(RECORDED_MS > 0.22);
        assert!(RECORDED_MS <= PENDING_CAP_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
    }

    #[test]
    fn refuse_other_taps() {
        assert!(TaaSeal::default().seal(4).is_err());
    }

    #[test]
    fn tool_one_shot_unmeasured() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("taa_seal", json!({"taps": 9})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["source"], "measure_pending");
        assert_eq!(out["taps"], 9);
        assert_eq!(out["full_res"], true);
        assert_eq!(out["not"], "taa_panel");
        assert!(out.get("adapter").is_none());
        assert!(out.get("measured_worst_ms").is_none());
        assert!(out["recorded_ms"].as_f64().unwrap() <= PENDING_CAP_MS);
    }
}
