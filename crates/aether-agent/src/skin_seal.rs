//! SkinSeal — recorded skinned-mesh batch. Not an Animation Blueprint or skeletal panel.
//! HighPerformance adapter. On this PC that is the RX 7900 XTX.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"chars":64}"#;
pub const CHARS: u32 = 64;
pub const BONES: u32 = 30;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Two `cargo bench -p aether-render --bench skin_frame` runs: 0.1050 and 0.0894 ms.
pub const MEASURED_WORST_MS: f64 = 0.1050;
/// Ceiling above the worse sample.
pub const RECORDED_MS: f64 = 0.12;
pub const ADAPTER: &str = "AMD Radeon RX 7900 XTX (Vulkan)";
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct SkinSeal {
    pub last_hash: Option<String>,
}

impl SkinSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, chars: u32) -> Result<Value, String> {
        if chars != CHARS {
            return Err("chars must be 64 (recorded sample)".into());
        }
        let hash = fnv_digest(&format!("skin|chars={CHARS}|bones={BONES}|ms={RECORDED_MS}|{ADAPTER}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "skin_hash": hash,
            "chars": CHARS,
            "bones": BONES,
            "influences": 2,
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
            "technique": "skin_seal",
            "not": "anim_blueprint",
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
        assert_eq!(CHARS, 64);
        assert_eq!(BONES, 30);
        assert!(RECORDED_MS >= MEASURED_WORST_MS);
        assert!(BUDGET_MS / RECORDED_MS >= 2.0);
        assert!(schema_tokens() <= 16);
    }

    #[test]
    fn refuse_other_count() {
        assert!(SkinSeal::default().seal(8).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("skin_seal", json!({"chars": 64})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["bones"], 30);
        assert_eq!(out["influences"], 2);
        assert_eq!(out["adapter"], ADAPTER);
        assert_eq!(out["not"], "anim_blueprint");
    }
}
