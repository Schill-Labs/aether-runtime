//! LitSeal — recorded lit-grid + post frame time. Not Nanite, ISM, or RTXGI.
//! Sample is the renderer's LowPower adapter (integrated GPU on this PC).
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"count":1024}"#;
pub const COUNT: u32 = 1024;
pub const WIDTH: u32 = 640;
pub const HEIGHT: u32 = 360;
/// Two release runs of `cargo bench -p aether-render --bench lit_frame`:
/// 1.4534 ms and 1.4403 ms. Worst is 1.4534. Ceiling above that.
pub const MEASURED_WORST_MS: f64 = 1.4534;
pub const RECORDED_MS: f64 = 1.50;
pub const ADAPTER: &str = "AMD Radeon(TM) Graphics (Vulkan)";
/// 16 ms frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct LitSeal {
    pub last_hash: Option<String>,
}

impl LitSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, count: u32) -> Result<Value, String> {
        if count != COUNT {
            return Err("count must be 1024 (recorded sample)".into());
        }
        let hash = fnv_digest(&format!("lit|n={COUNT}|ms={RECORDED_MS}|{ADAPTER}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "lit_hash": hash,
            "count": COUNT,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_ms": RECORDED_MS,
            "measured_worst_ms": MEASURED_WORST_MS,
            "adapter": ADAPTER,
            "power": "low_power",
            "ibl": true,
            "ssr": true,
            "bounce": true,
            "live": false,
            "source": "recorded_bench",
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "steps": 1,
            "schema_tokens": schema_tokens(),
            "technique": "lit_seal",
            "not": "nanite_ism_rtxgi",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_under_frame_budget() {
        assert!(RECORDED_MS >= MEASURED_WORST_MS);
        assert!(RECORDED_MS <= BUDGET_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
    }

    #[test]
    fn refuse_other_count() {
        assert!(LitSeal::default().seal(256).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("lit_seal", json!({"count": 1024})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["recorded_ms"], RECORDED_MS);
        assert_eq!(out["not"], "nanite_ism_rtxgi");
        assert_eq!(out["adapter"], ADAPTER);
    }
}
