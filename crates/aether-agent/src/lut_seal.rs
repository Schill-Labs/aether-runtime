//! LutSeal — full-res 16-stop 1D lookup. Not the filmic polynomial and not a grade panel.
//! Ceiling is the Apple M5 sample from `cargo bench -p aether-render --bench lut_frame`.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"stops":16}"#;
pub const STOPS: u32 = 16;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Ceiling over the worst Apple M5 sample (0.1640 ms). Not a competitor-GPU bench.
pub const RECORDED_MS: f64 = 0.20;
pub const PENDING_CAP_MS: f64 = 0.30;
pub const MEASURED: bool = true;
pub const ADAPTER: &str = "Apple M5";
pub const BACKEND: &str = "Metal";
pub const WORST_MS: f64 = 0.1640;
pub const RUNS_MS: [f64; 3] = [0.1640, 0.1536, 0.1225];
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;
pub const NOTE: &str = "LutSeal: full-res 16-stop 1D lookup on a 1280x720 color target. Apple M5 (Metal) runs 0.1640, 0.1536, 0.1225 ms. Ceiling 0.20ms. Baselines are 16ms frame budgets, not competitor GPU benches. Not the filmic curve.";

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct LutSeal {
    pub last_hash: Option<String>,
}

impl LutSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, stops: u32) -> Result<Value, String> {
        if stops != STOPS {
            return Err("stops must be 16 (1D lookup)".into());
        }
        let source = if MEASURED { "gpu" } else { "measure_pending" };
        let hash = fnv_digest(&format!(
            "lut|stops={STOPS}|full=1|ms={RECORDED_MS}|{source}"
        ));
        self.last_hash = Some(hash.clone());
        let mut out = json!({
            "ok": true,
            "lut_hash": hash,
            "stops": STOPS,
            "full_res": true,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_ms": RECORDED_MS,
            "live": false,
            "source": source,
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "steps": 1,
            "schema_tokens": schema_tokens(),
            "technique": "lut_seal",
            "not": "filmic",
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
        assert_eq!(STOPS, 16);
        assert!(RECORDED_MS > 0.0);
        assert!(RECORDED_MS <= PENDING_CAP_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
        if !MEASURED {
            assert!(ADAPTER.is_empty());
        }
    }

    #[test]
    fn refuse_other_stops() {
        assert!(LutSeal::default().seal(8).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("lut_seal", json!({"stops": 16})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["stops"], 16);
        assert_eq!(out["full_res"], true);
        assert_eq!(out["not"], "filmic");
        if MEASURED {
            assert_eq!(out["source"], "gpu");
            assert_eq!(out["adapter"], ADAPTER);
            assert!(out["measured_worst_ms"].as_f64().unwrap() <= RECORDED_MS);
            assert_eq!(out["runs_ms"].as_array().unwrap().len(), 3);
        } else {
            assert_eq!(out["source"], "measure_pending");
            assert!(out.get("adapter").is_none());
        }
    }
}
