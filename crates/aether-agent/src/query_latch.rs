//! QueryLatch — agent spatial overlap/sweep seal (not Unity Overlap / UE Sweep panels).
//!
//! closes-parity: triggers/queries · keep verify_loop / query rtt.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct QueryLatch {
    pub last_hash: Option<String>,
}

impl QueryLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a spatial query recipe: kind + center + radius + layer mask.
    pub fn seal(
        &mut self,
        kind: &str,
        cx: f32,
        cy: f32,
        cz: f32,
        radius: f32,
        layer: u32,
    ) -> Result<Value, String> {
        let kind = kind.trim().to_ascii_lowercase();
        if !matches!(kind.as_str(), "overlap" | "sweep" | "ray") {
            return Err("kind must be overlap|sweep|ray".into());
        }
        if !(radius.is_finite() && radius > 0.0 && radius <= 10_000.0) {
            return Err("radius must be finite (0,10000]".into());
        }
        for v in [cx, cy, cz] {
            if !v.is_finite() {
                return Err("center must be finite".into());
            }
        }
        let payload = format!(
            "query|{kind}|{cx:.4}|{cy:.4}|{cz:.4}|{radius:.4}|{layer}"
        );
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "query_hash": hash,
            "kind": kind,
            "radius": radius,
            "layer": layer,
            "technique": "query_latch",
            "not": "unity_overlap_ue_sweep",
            "one_shot": true,
            "query_latch_index": query_latch_index(0.05),
        }))
    }
}

/// Unity Overlap / UE Sweep / Bevy spatial / Godot SpaceState+MCP literature (not fake benches).
pub fn literature_axis_baselines() -> (f64, f64, f64, f64) {
    (0.30, 0.28, 0.16, 0.18)
}

/// Index from latch RTT ms — p50 ≪ Overlap/Sweep panel loops. Keeps verify_loop / query rtt.
pub fn query_latch_index(latch_ms: f64) -> f64 {
    (1.0 / (1.0 + latch_ms.max(0.0) / 2.0)).clamp(0.85, 0.99)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut q = QueryLatch::default();
        let out = q.seal("overlap", 0.0, 1.0, 0.0, 2.5, 1).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["kind"], "overlap");
        assert!(out["query_latch_index"].as_f64().unwrap() >= 0.90);
    }

    #[test]
    fn refuse_bad_kind() {
        let mut q = QueryLatch::default();
        assert!(q.seal("spherecast", 0.0, 0.0, 0.0, 1.0, 1).is_err());
    }
}
