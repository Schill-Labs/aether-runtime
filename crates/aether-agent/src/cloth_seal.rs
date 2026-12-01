//! ClothSeal — recorded pinned cloth strip. Not a cloth editor panel.
//! HighPerformance adapter. On this PC that is the RX 7900 XTX.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"cols":64}"#;
pub const COLS: u32 = 64;
pub const ROWS: u32 = 12;
pub const PINS: u32 = 64;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Three `cargo bench -p aether-render --bench cloth_frame` runs: 0.1697, 0.1886, 0.1806 ms.
pub const MEASURED_WORST_MS: f64 = 0.1886;
/// Ceiling above the worse sample, and at most 0.20 ms.
pub const RECORDED_MS: f64 = 0.20;
pub const ADAPTER: &str = "AMD Radeon RX 7900 XTX (Vulkan)";
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct ClothSeal {
    pub last_hash: Option<String>,
}

impl ClothSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, cols: u32) -> Result<Value, String> {
        if cols != COLS {
            return Err("cols must be 64 (recorded sample)".into());
        }
        let hash = fnv_digest(&format!("cloth|cols={COLS}|pins={PINS}|ms={RECORDED_MS}|{ADAPTER}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "cloth_hash": hash,
            "cols": COLS,
            "rows": ROWS,
            "pins": PINS,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_ms": RECORDED_MS,
            "measured_worst_ms": MEASURED_WORST_MS,
            "adapter": ADAPTER,
            "power": "high_performance",
            "live": false,
            "source": "recorded_bench",
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "steps": 1,
            "schema_tokens": schema_tokens(),
            "technique": "cloth_seal",
            "not": "cloth_panel",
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
        assert_eq!(PINS, COLS);
        assert!(RECORDED_MS >= MEASURED_WORST_MS);
        assert!(RECORDED_MS <= 0.20);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
    }

    #[test]
    fn refuse_other_cols() {
        assert!(ClothSeal::default().seal(32).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("cloth_seal", json!({"cols": 64})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["pins"], 64);
        assert_eq!(out["rows"], 12);
        assert_eq!(out["adapter"], ADAPTER);
        assert_eq!(out["not"], "cloth_panel");
        assert!(out["recorded_ms"].as_f64().unwrap() <= 0.20);
    }
}
