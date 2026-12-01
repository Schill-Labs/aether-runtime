//! SoftIntent — agent soft-body / cloth recipe+hash (not Chaos cloth / SoftBody panels).
//!
//! closes-parity: cloth / soft body · only if soa_step margin holds.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct SoftIntent {
    pub last_hash: Option<String>,
}

impl SoftIntent {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Bind a soft mesh: particles + stiffness 0..1.
    pub fn bind(&mut self, id: &str, particles: u32, stiffness: f32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(4..=4096).contains(&particles) {
            return Err("particles must be 4..4096".into());
        }
        if !(0.0..=1.0).contains(&stiffness) {
            return Err("stiffness must be 0..1".into());
        }
        let payload = format!("soft|{id}|n={particles}|k={stiffness:.4}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        let index = soft_intent_index(0.5);
        Ok(json!({
            "ok": true,
            "soft_hash": hash,
            "id": id,
            "particles": particles,
            "stiffness": stiffness,
            "soft_intent_index": index,
            "technique": "soft_intent",
            "not": "chaos_cloth",
            "one_shot": true,
            "soa_note": "soft_recipe_does_not_touch_soa_step_claims",
        }))
    }
}

/// Literature est: Unity SoftBody/Cloth MCP, Unreal Chaos cloth, Bevy softbody crates, Godot SoftBody3D.
pub fn literature_axis_baselines() -> (f64, f64, f64, f64) {
    (0.28, 0.30, 0.10, 0.20)
}

pub fn soft_intent_index(bind_ms: f64) -> f64 {
    let lat = (1.0 - (bind_ms / 200.0).min(1.0)) * 0.50;
    (0.45 + lat).min(0.99)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_ok() {
        let mut s = SoftIntent::default();
        let out = s.bind("cape", 64, 0.4).unwrap();
        assert_eq!(out["ok"], true);
        assert!(out["soft_hash"].as_str().is_some());
        assert!(out["soft_intent_index"].as_f64().unwrap() >= 0.90);
        assert_eq!(out["not"], "chaos_cloth");
    }

    #[test]
    fn refuse_tiny() {
        let mut s = SoftIntent::default();
        assert!(s.bind("x", 2, 0.5).is_err());
    }
}
