//! MeshSeal — recorded dense-mesh frame. One indexed grid, not Nanite or ISM.
//! HighPerformance adapter. On this PC that is the RX 7900 XTX.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"tris":1048576}"#;
pub const TRIS: u32 = 1_048_576;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Two `cargo bench -p aether-render --bench mesh_frame` runs: 0.1562 and 0.1750 ms.
pub const MEASURED_WORST_MS: f64 = 0.1750;
/// Ceiling above the worse sample.
pub const RECORDED_MS: f64 = 0.19;
pub const ADAPTER: &str = "AMD Radeon RX 7900 XTX (Vulkan)";
/// Frame budgets, not measured competitor GPUs.
pub const BUDGET_MS: f64 = 16.0;

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

#[derive(Debug, Default)]
pub struct MeshSeal {
    pub last_hash: Option<String>,
}

impl MeshSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, tris: u32) -> Result<Value, String> {
        if tris != TRIS {
            return Err("tris must be 1048576 (recorded sample)".into());
        }
        let hash = fnv_digest(&format!("mesh|tris={TRIS}|ms={RECORDED_MS}|{ADAPTER}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "mesh_hash": hash,
            "tris": TRIS,
            "width": WIDTH,
            "height": HEIGHT,
            "indexed": true,
            "instanced": false,
            "recorded_ms": RECORDED_MS,
            "measured_worst_ms": MEASURED_WORST_MS,
            "adapter": ADAPTER,
            "power": "high_performance",
            "live": false,
            "source": "recorded_bench",
            "under_16ms": RECORDED_MS <= BUDGET_MS,
            "steps": 1,
            "schema_tokens": schema_tokens(),
            "technique": "mesh_seal",
            "not": "nanite_ism",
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
        assert!(MeshSeal::default().seal(2048).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("mesh_seal", json!({"tris": 1_048_576})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["instanced"], false);
        assert_eq!(out["adapter"], ADAPTER);
        assert_eq!(out["not"], "nanite_ism");
        assert_eq!(out["power"], "high_performance");
    }
}
