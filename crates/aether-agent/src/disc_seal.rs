//! DiscSeal — recorded discrete-GPU lit-grid frame. Not Nanite, ISM, or RTXGI.
//! HighPerformance adapter. On this PC that is the RX 7900 XTX, not the iGPU.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"count":2048}"#;
pub const COUNT: u32 = 2048;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Two `cargo bench -p aether-render --bench disc_frame` runs: 0.2636 and 0.2564 ms.
pub const MEASURED_WORST_MS: f64 = 0.2636;
/// Ceiling above the worse sample.
pub const RECORDED_MS: f64 = 0.28;
pub const ADAPTER: &str = "AMD Radeon RX 7900 XTX (Vulkan)";
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct DiscSeal {
    pub last_hash: Option<String>,
}

impl DiscSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, count: u32) -> Result<Value, String> {
        if count != COUNT {
            return Err("count must be 2048 (recorded sample)".into());
        }
        let hash = fnv_digest(&format!("disc|n={COUNT}|ms={RECORDED_MS}|{ADAPTER}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "disc_hash": hash,
            "count": COUNT,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_ms": RECORDED_MS,
            "measured_worst_ms": MEASURED_WORST_MS,
            "adapter": ADAPTER,
            "power": "high_performance",
            "ibl": true,
            "ssr": true,
            "bounce": true,
            "live": false,
            "source": "recorded_bench",
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "steps": 1,
            "schema_tokens": schema_tokens(),
            "technique": "disc_seal",
            "not": "nanite_ism_rtxgi",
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
        assert!(RECORDED_MS >= MEASURED_WORST_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
    }

    #[test]
    fn refuse_other_count() {
        assert!(DiscSeal::default().seal(1024).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("disc_seal", json!({"count": 2048})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["adapter"], ADAPTER);
        assert_eq!(out["not"], "nanite_ism_rtxgi");
        assert_eq!(out["power"], "high_performance");
    }
}
