//! ShadowSeal — recorded 9-tap PCF shadow frame. Not VSM, PCSS, or ray-traced shadows.
//! HighPerformance adapter. On this PC that is the RX 7900 XTX.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"map":2048}"#;
pub const MAP: u32 = 2048;
pub const TAPS: u32 = 9;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Two `cargo bench -p aether-render --bench shadow_frame` runs: 0.1307 and 0.1254 ms.
pub const MEASURED_WORST_MS: f64 = 0.1307;
/// Ceiling above the worse sample.
pub const RECORDED_MS: f64 = 0.15;
pub const ADAPTER: &str = "AMD Radeon RX 7900 XTX (Vulkan)";
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct ShadowSeal {
    pub last_hash: Option<String>,
}

impl ShadowSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, map: u32) -> Result<Value, String> {
        if map != MAP {
            return Err("map must be 2048 (recorded sample)".into());
        }
        let hash = fnv_digest(&format!("shadow|map={MAP}|taps={TAPS}|ms={RECORDED_MS}|{ADAPTER}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "shadow_hash": hash,
            "map": MAP,
            "taps": TAPS,
            "width": WIDTH,
            "height": HEIGHT,
            "casters": 64,
            "recorded_ms": RECORDED_MS,
            "measured_worst_ms": MEASURED_WORST_MS,
            "adapter": ADAPTER,
            "power": "high_performance",
            "live": false,
            "source": "recorded_bench",
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "steps": 1,
            "schema_tokens": schema_tokens(),
            "technique": "pcf9",
            "not": "vsm_pcss_rtxgi",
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
        assert_eq!(TAPS, 9);
        assert!(RECORDED_MS >= MEASURED_WORST_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
    }

    #[test]
    fn refuse_other_map() {
        assert!(ShadowSeal::default().seal(1024).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("shadow_seal", json!({"map": 2048})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["taps"], 9);
        assert_eq!(out["adapter"], ADAPTER);
        assert_eq!(out["not"], "vsm_pcss_rtxgi");
        assert_eq!(out["technique"], "pcf9");
    }
}
