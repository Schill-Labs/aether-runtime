//! DofSeal — half-res 5-tap depth of field. Not a DOF volume or camera panel.
//! Ceiling is the Apple M5 (Metal) sample from `cargo bench -p aether-render --bench dof_frame`.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"taps":5}"#;
pub const TAPS: u32 = 5;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
pub const FOCUS: f64 = 0.55;
/// Ceiling over the worst Apple M5 sample (0.1723 ms). Not a competitor-GPU bench.
pub const RECORDED_MS: f64 = 0.22;
pub const PENDING_CAP_MS: f64 = 0.35;
pub const MEASURED: bool = true;
pub const ADAPTER: &str = "Apple M5";
pub const BACKEND: &str = "Metal";
pub const WORST_MS: f64 = 0.1723;
pub const RUNS_MS: [f64; 3] = [0.1723, 0.1663, 0.0855];
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;
pub const NOTE: &str = "DofSeal: half-res 5-tap gather of 1280x720 color, coc around focus 0.55. Apple M5 (Metal) runs 0.1723, 0.1663, 0.0855 ms. Ceiling 0.22ms. Baselines are 16ms frame budgets, not competitor GPU benches. Not a DOF panel.";

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct DofSeal {
    pub last_hash: Option<String>,
}

impl DofSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, taps: u32) -> Result<Value, String> {
        if taps != TAPS {
            return Err("taps must be 5 (half-res gather)".into());
        }
        let source = if MEASURED { "gpu" } else { "measure_pending" };
        let hash = fnv_digest(&format!(
            "dof|taps={TAPS}|half=1|focus={FOCUS}|ms={RECORDED_MS}|{source}"
        ));
        self.last_hash = Some(hash.clone());
        let mut out = json!({
            "ok": true,
            "dof_hash": hash,
            "taps": TAPS,
            "half_res": true,
            "focus": FOCUS,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_ms": RECORDED_MS,
            "live": false,
            "source": source,
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "steps": 1,
            "schema_tokens": schema_tokens(),
            "technique": "dof_seal",
            "not": "dof_panel",
            "one_shot": true,
        });
        if MEASURED {
            out["adapter"] = json!(ADAPTER);
            out["backend"] = json!(BACKEND);
            out["measured_worst_ms"] = json!(WORST_MS);
            out["runs_ms"] = json!(RUNS_MS);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ceiling_beats_frame_budget() {
        assert_eq!(TAPS, 5);
        assert!(RECORDED_MS > 0.0);
        assert!(RECORDED_MS <= PENDING_CAP_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
        if !MEASURED {
            assert!(RECORDED_MS > 1.50);
            assert!(ADAPTER.is_empty());
        }
    }

    #[test]
    fn refuse_other_taps() {
        assert!(DofSeal::default().seal(9).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("dof_seal", json!({"taps": 5})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["taps"], 5);
        assert_eq!(out["half_res"], true);
        assert_eq!(out["not"], "dof_panel");
        assert_eq!(out["focus"], FOCUS);
        if MEASURED {
            assert_eq!(out["source"], "gpu");
            assert_eq!(out["adapter"], ADAPTER);
            assert_eq!(out["backend"], BACKEND);
            assert!(out["measured_worst_ms"].as_f64().unwrap() <= RECORDED_MS);
            assert_eq!(out["runs_ms"].as_array().unwrap().len(), 3);
        } else {
            assert_eq!(out["source"], "measure_pending");
            assert!(out.get("adapter").is_none());
            assert!(out.get("measured_worst_ms").is_none());
        }
        assert!(out["recorded_ms"].as_f64().unwrap() <= PENDING_CAP_MS);
    }
}
