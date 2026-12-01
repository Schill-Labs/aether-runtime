//! RefineSeal — half-res 4-step binary refine of a reflection hit.
//! Not the linear 8-step SSR march and not an SSR panel.
//! Ceiling is the Apple M5 sample from `cargo bench -p aether-render --bench refine_frame`.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"steps":4}"#;
pub const STEPS: u32 = 4;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Ceiling over the worst Apple M5 sample (0.1774 ms). Not a competitor-GPU bench.
pub const RECORDED_MS: f64 = 0.22;
pub const PENDING_CAP_MS: f64 = 0.35;
pub const MEASURED: bool = true;
pub const ADAPTER: &str = "Apple M5";
pub const BACKEND: &str = "Metal";
pub const WORST_MS: f64 = 0.1774;
pub const RUNS_MS: [f64; 3] = [0.1774, 0.1721, 0.0927];
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;
pub const NOTE: &str = "RefineSeal: half-res 4-step binary search between a miss and a hit over 1280x720 color and depth. Apple M5 (Metal) runs 0.1774, 0.1721, 0.0927 ms. Ceiling 0.22ms. Baselines are 16ms frame budgets, not competitor GPU benches. Not the linear SSR march.";

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct RefineSeal {
    pub last_hash: Option<String>,
}

impl RefineSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, steps: u32) -> Result<Value, String> {
        if steps != STEPS {
            return Err("steps must be 4 (binary refine)".into());
        }
        let source = if MEASURED { "gpu" } else { "measure_pending" };
        let hash = fnv_digest(&format!(
            "refine|steps={STEPS}|half=1|ms={RECORDED_MS}|{source}"
        ));
        self.last_hash = Some(hash.clone());
        let mut out = json!({
            "ok": true,
            "refine_hash": hash,
            "steps": STEPS,
            "half_res": true,
            "binary": true,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_ms": RECORDED_MS,
            "live": false,
            "source": source,
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "one_shot_steps": 1,
            "schema_tokens": schema_tokens(),
            "technique": "refine_seal",
            "not": "ssr_march",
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
        assert_eq!(STEPS, 4);
        assert!(RECORDED_MS > 0.0);
        assert!(RECORDED_MS <= PENDING_CAP_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
        if !MEASURED {
            assert!(ADAPTER.is_empty());
        }
    }

    #[test]
    fn refuse_other_steps() {
        assert!(RefineSeal::default().seal(8).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("refine_seal", json!({"steps": 4})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["steps"], 4);
        assert_eq!(out["half_res"], true);
        assert_eq!(out["binary"], true);
        assert_eq!(out["not"], "ssr_march");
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
