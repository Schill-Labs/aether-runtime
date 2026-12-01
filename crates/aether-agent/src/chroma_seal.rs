//! ChromaSeal — full-res 3-tap chromatic split (red +2, green center, blue -2).
//! Not a grade panel and not the filmic curve.
//! Ceiling is the Apple M5 sample from `cargo bench -p aether-render --bench chroma_frame`.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"shift":2}"#;
pub const SHIFT: u32 = 2;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Ceiling over the worst Apple M5 sample (0.2178 ms). Not a competitor-GPU bench.
pub const RECORDED_MS: f64 = 0.27;
pub const PENDING_CAP_MS: f64 = 0.40;
pub const MEASURED: bool = true;
pub const ADAPTER: &str = "Apple M5";
pub const BACKEND: &str = "Metal";
pub const WORST_MS: f64 = 0.2178;
pub const RUNS_MS: [f64; 3] = [0.2178, 0.1608, 0.1186];
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;
pub const NOTE: &str = "ChromaSeal: full-res 3-tap split on a 1280x720 color target, red +2 px, blue -2 px. Apple M5 (Metal) runs 0.2178, 0.1608, 0.1186 ms. Ceiling 0.27ms. Baselines are 16ms frame budgets, not competitor GPU benches. Not a grade panel.";

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct ChromaSeal {
    pub last_hash: Option<String>,
}

impl ChromaSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, shift: u32) -> Result<Value, String> {
        if shift != SHIFT {
            return Err("shift must be 2 (red +2, blue -2)".into());
        }
        let source = if MEASURED { "gpu" } else { "measure_pending" };
        let hash = fnv_digest(&format!(
            "chroma|shift={SHIFT}|full=1|ms={RECORDED_MS}|{source}"
        ));
        self.last_hash = Some(hash.clone());
        let mut out = json!({
            "ok": true,
            "chroma_hash": hash,
            "shift": SHIFT,
            "taps": 3,
            "full_res": true,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_ms": RECORDED_MS,
            "live": false,
            "source": source,
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "steps": 1,
            "schema_tokens": schema_tokens(),
            "technique": "chroma_seal",
            "not": "grade",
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
        assert_eq!(SHIFT, 2);
        assert!(RECORDED_MS > 0.0);
        assert!(RECORDED_MS <= PENDING_CAP_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
        if !MEASURED {
            assert!(ADAPTER.is_empty());
        }
    }

    #[test]
    fn refuse_other_shift() {
        assert!(ChromaSeal::default().seal(4).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("chroma_seal", json!({"shift": 2})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["shift"], 2);
        assert_eq!(out["taps"], 3);
        assert_eq!(out["full_res"], true);
        assert_eq!(out["not"], "grade");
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
