//! SsrSeal — half-res 4-step screen-space reflection march. Not Lumen or a reflection panel.
//! Ceiling is measure-pending. This draft has no Metal (or other) adapter sample.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"steps":4}"#;
pub const STEPS: u32 = 4;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Above measured AoSeal / DofSeal ceilings (0.22 ms). Not a measured frame.
pub const RECORDED_MS: f64 = 0.45;
/// Pending ceiling stays at most 0.80 ms until a HighPerformance sample replaces it.
pub const PENDING_CAP_MS: f64 = 0.80;
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct SsrSeal {
    pub last_hash: Option<String>,
}

impl SsrSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, steps: u32) -> Result<Value, String> {
        if steps != STEPS {
            return Err("steps must be 4 (pending march)".into());
        }
        let hash = fnv_digest(&format!("ssr|steps={STEPS}|half=1|ms={RECORDED_MS}|pending"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "ssr_hash": hash,
            "steps": STEPS,
            "half_res": true,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_ms": RECORDED_MS,
            "live": false,
            "source": "measure_pending",
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "schema_tokens": schema_tokens(),
            "technique": "ssr_seal",
            "not": "lumen",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_ceiling_slower_than_ao_dof() {
        assert_eq!(STEPS, 4);
        assert!(RECORDED_MS > 0.22);
        assert!(RECORDED_MS <= PENDING_CAP_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
    }

    #[test]
    fn refuse_other_steps() {
        assert!(SsrSeal::default().seal(16).is_err());
    }

    #[test]
    fn tool_one_shot_unmeasured() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("ssr_seal", json!({"steps": 4})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["source"], "measure_pending");
        assert_eq!(out["steps"], 4);
        assert_eq!(out["half_res"], true);
        assert_eq!(out["not"], "lumen");
        assert!(out.get("adapter").is_none());
        assert!(out.get("measured_worst_ms").is_none());
        assert!(out["recorded_ms"].as_f64().unwrap() <= PENDING_CAP_MS);
    }
}
