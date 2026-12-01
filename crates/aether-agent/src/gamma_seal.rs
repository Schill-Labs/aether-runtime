//! GammaSeal — full-res power curve, one luminance tap. Not a gamma panel.
//! Ceiling is measure-pending. This draft has no Metal adapter sample.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"taps":1}"#;
pub const TAPS: u32 = 1;
pub const GAMMA: f64 = 2.2;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Above the PosterSeal pending ceiling (2.50 ms). Not a measured frame.
pub const RECORDED_MS: f64 = 2.70;
pub const PENDING_CAP_MS: f64 = 3.0;
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct GammaSeal {
    pub last_hash: Option<String>,
}

impl GammaSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, taps: u32) -> Result<Value, String> {
        if taps != TAPS {
            return Err("taps must be 1 (pending gamma 2.2)".into());
        }
        let hash = fnv_digest(&format!("gamma|taps={TAPS}|g={GAMMA}|ms={RECORDED_MS}|pending"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "gamma_hash": hash,
            "taps": TAPS,
            "gamma": GAMMA,
            "full_res": true,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_ms": RECORDED_MS,
            "live": false,
            "source": "measure_pending",
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "schema_tokens": schema_tokens(),
            "technique": "gamma_seal",
            "not": "gamma_panel",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_ceiling_above_poster() {
        assert_eq!(TAPS, 1);
        assert!((GAMMA - 2.2).abs() < 1e-9);
        assert!(RECORDED_MS > 2.50);
        assert!(RECORDED_MS <= PENDING_CAP_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
    }

    #[test]
    fn refuse_other_taps() {
        assert!(GammaSeal::default().seal(2).is_err());
    }

    #[test]
    fn tool_one_shot_unmeasured() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("gamma_seal", json!({"taps": 1})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["source"], "measure_pending");
        assert_eq!(out["taps"], 1);
        assert_eq!(out["gamma"], 2.2);
        assert_eq!(out["not"], "gamma_panel");
        assert!(out.get("adapter").is_none());
        assert!(out.get("measured_worst_ms").is_none());
        assert!(out["recorded_ms"].as_f64().unwrap() <= PENDING_CAP_MS);
    }
}
