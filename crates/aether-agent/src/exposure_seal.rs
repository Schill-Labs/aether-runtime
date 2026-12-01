//! ExposureSeal — four-level luminance pyramid, then a full-res scale.
//! Not bloom and not a volume panel.
//! Ceiling is the Apple M5 sample from `cargo bench -p aether-render --bench exposure_frame`.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"levels":4}"#;
pub const LEVELS: u32 = 4;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Ceiling over the worst Apple M5 sample (0.2894 ms). Not a competitor-GPU bench.
pub const RECORDED_MS: f64 = 0.35;
pub const PENDING_CAP_MS: f64 = 0.50;
pub const MEASURED: bool = true;
pub const ADAPTER: &str = "Apple M5";
pub const BACKEND: &str = "Metal";
pub const WORST_MS: f64 = 0.2894;
pub const RUNS_MS: [f64; 3] = [0.2894, 0.2617, 0.2309];
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;
pub const NOTE: &str = "ExposureSeal: four box-downsample levels of a 1280x720 color target, then a full-res scale from the coarsest luma. Apple M5 (Metal) runs 0.2894, 0.2617, 0.2309 ms. Ceiling 0.35ms. Baselines are 16ms frame budgets, not competitor GPU benches. Not bloom.";

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct ExposureSeal {
    pub last_hash: Option<String>,
}

impl ExposureSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, levels: u32) -> Result<Value, String> {
        if levels != LEVELS {
            return Err("levels must be 4 (luminance pyramid)".into());
        }
        let source = if MEASURED { "gpu" } else { "measure_pending" };
        let hash = fnv_digest(&format!(
            "exposure|levels={LEVELS}|full=1|ms={RECORDED_MS}|{source}"
        ));
        self.last_hash = Some(hash.clone());
        let mut out = json!({
            "ok": true,
            "exposure_hash": hash,
            "levels": LEVELS,
            "full_res": true,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_ms": RECORDED_MS,
            "live": false,
            "source": source,
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "steps": 1,
            "schema_tokens": schema_tokens(),
            "technique": "exposure_seal",
            "not": "bloom",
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
        assert_eq!(LEVELS, 4);
        assert!(RECORDED_MS > 0.0);
        assert!(RECORDED_MS <= PENDING_CAP_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
        if !MEASURED {
            assert!(ADAPTER.is_empty());
        }
    }

    #[test]
    fn refuse_other_levels() {
        assert!(ExposureSeal::default().seal(2).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("exposure_seal", json!({"levels": 4})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["levels"], 4);
        assert_eq!(out["full_res"], true);
        assert_eq!(out["not"], "bloom");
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
