//! HueSeal — full-res channel rotate, one color tap. Not a hue panel.
//! Ceiling is measure-pending. This draft has no Metal adapter sample.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"taps":1}"#;
pub const TAPS: u32 = 1;
pub const DEGREES: f64 = 15.0;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Above the SatSeal pending ceiling (3.10 ms). Not a measured frame.
pub const RECORDED_MS: f64 = 3.30;
pub const PENDING_CAP_MS: f64 = 3.60;
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct HueSeal {
    pub last_hash: Option<String>,
}

impl HueSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, taps: u32) -> Result<Value, String> {
        if taps != TAPS {
            return Err("taps must be 1 (pending hue 15)".into());
        }
        let hash = fnv_digest(&format!("hue|taps={TAPS}|deg={DEGREES}|ms={RECORDED_MS}|pending"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "hue_hash": hash,
            "taps": TAPS,
            "degrees": DEGREES,
            "full_res": true,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_ms": RECORDED_MS,
            "live": false,
            "source": "measure_pending",
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "schema_tokens": schema_tokens(),
            "technique": "hue_seal",
            "not": "hue_panel",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_ceiling_above_sat() {
        assert_eq!(TAPS, 1);
        assert!((DEGREES - 15.0).abs() < 1e-9);
        assert!(RECORDED_MS > 3.10);
        assert!(RECORDED_MS <= PENDING_CAP_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
    }

    #[test]
    fn refuse_other_taps() {
        assert!(HueSeal::default().seal(3).is_err());
    }

    #[test]
    fn tool_one_shot_unmeasured() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("hue_seal", json!({"taps": 1})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["source"], "measure_pending");
        assert_eq!(out["taps"], 1);
        assert_eq!(out["degrees"], 15.0);
        assert_eq!(out["not"], "hue_panel");
        assert!(out.get("adapter").is_none());
        assert!(out.get("measured_worst_ms").is_none());
        assert!(out["recorded_ms"].as_f64().unwrap() <= PENDING_CAP_MS);
    }
}
