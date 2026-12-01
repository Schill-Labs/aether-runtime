//! BloomSeal — recorded threshold plus 5-tap blur. Not a bloom volume panel.
//! HighPerformance adapter. On this PC that is the RX 7900 XTX.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"taps":5}"#;
pub const TAPS: u32 = 5;
pub const THRESHOLD: f32 = 0.65;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Three `cargo bench -p aether-render --bench bloom_frame` runs: 0.1241, 0.1484, 0.1275 ms.
pub const MEASURED_WORST_MS: f64 = 0.1484;
/// Ceiling above the worse sample, and at most 0.30 ms.
pub const RECORDED_MS: f64 = 0.18;
pub const ADAPTER: &str = "AMD Radeon RX 7900 XTX (Vulkan)";
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct BloomSeal {
    pub last_hash: Option<String>,
}

impl BloomSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, taps: u32) -> Result<Value, String> {
        if taps != TAPS {
            return Err("taps must be 5 (recorded sample)".into());
        }
        let hash = fnv_digest(&format!("bloom|taps={TAPS}|th={THRESHOLD}|ms={RECORDED_MS}|{ADAPTER}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "bloom_hash": hash,
            "taps": TAPS,
            "threshold": THRESHOLD,
            "width": WIDTH,
            "height": HEIGHT,
            "half_res": true,
            "recorded_ms": RECORDED_MS,
            "measured_worst_ms": MEASURED_WORST_MS,
            "adapter": ADAPTER,
            "power": "high_performance",
            "live": false,
            "source": "recorded_bench",
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "steps": 1,
            "schema_tokens": schema_tokens(),
            "technique": "bloom_seal",
            "not": "bloom_panel",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_on_discrete_budget() {
        assert!(ADAPTER.contains("7900"));
        assert_eq!(TAPS, 5);
        assert!(RECORDED_MS >= MEASURED_WORST_MS);
        assert!(RECORDED_MS <= 0.30);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
    }

    #[test]
    fn refuse_other_taps() {
        assert!(BloomSeal::default().seal(9).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("bloom_seal", json!({"taps": 5})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["taps"], 5);
        assert_eq!(out["half_res"], true);
        assert_eq!(out["adapter"], ADAPTER);
        assert_eq!(out["not"], "bloom_panel");
        assert!(out["recorded_ms"].as_f64().unwrap() <= 0.30);
    }
}
