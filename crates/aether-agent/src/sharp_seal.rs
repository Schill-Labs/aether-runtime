//! SharpSeal — full-res 5-tap unsharp. Not a sharpen panel.
//! Ceiling is measure-pending. This draft has no Metal adapter sample.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"taps":5}"#;
pub const TAPS: u32 = 5;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Above the GradeSeal pending ceiling (1.10 ms). Not a measured frame.
pub const RECORDED_MS: f64 = 1.30;
pub const PENDING_CAP_MS: f64 = 1.60;
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct SharpSeal {
    pub last_hash: Option<String>,
}

impl SharpSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, taps: u32) -> Result<Value, String> {
        if taps != TAPS {
            return Err("taps must be 5 (pending unsharp)".into());
        }
        let hash = fnv_digest(&format!("sharp|taps={TAPS}|full=1|ms={RECORDED_MS}|pending"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "sharp_hash": hash,
            "taps": TAPS,
            "full_res": true,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_ms": RECORDED_MS,
            "live": false,
            "source": "measure_pending",
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "schema_tokens": schema_tokens(),
            "technique": "sharp_seal",
            "not": "sharp_panel",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_ceiling_above_grade() {
        assert_eq!(TAPS, 5);
        assert!(RECORDED_MS > 1.10);
        assert!(RECORDED_MS <= PENDING_CAP_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
    }

    #[test]
    fn refuse_other_taps() {
        assert!(SharpSeal::default().seal(1).is_err());
    }

    #[test]
    fn tool_one_shot_unmeasured() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("sharp_seal", json!({"taps": 5})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["source"], "measure_pending");
        assert_eq!(out["taps"], 5);
        assert_eq!(out["full_res"], true);
        assert_eq!(out["not"], "sharp_panel");
        assert!(out.get("adapter").is_none());
        assert!(out.get("measured_worst_ms").is_none());
        assert!(out["recorded_ms"].as_f64().unwrap() <= PENDING_CAP_MS);
    }
}
