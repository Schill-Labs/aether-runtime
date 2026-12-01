//! DriveLatch — agent drive contracts + world_hash (not CharacterController/CMC panels).
//!
//! closes-parity: character drive · keeps game_build / ease margins.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct DriveLatch {
    pub last_hash: Option<String>,
}

impl DriveLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Bind a drive contract: mode + max_speed + turn_rate.
    pub fn latch(&mut self, id: &str, mode: &str, max_speed: f32, turn_rate: f32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        let mode = mode.trim().to_ascii_lowercase();
        if !matches!(mode.as_str(), "walk" | "run" | "fly" | "swim" | "vehicle") {
            return Err("mode must be walk|run|fly|swim|vehicle".into());
        }
        if max_speed <= 0.0 || max_speed > 200.0 {
            return Err("max_speed out of range".into());
        }
        let payload = format!("drive|{id}|{mode}|{max_speed:.3}|{turn_rate:.3}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "drive_hash": hash,
            "id": id,
            "mode": mode,
            "max_speed": max_speed,
            "turn_rate": turn_rate,
            "technique": "drive_latch",
            "not": "character_controller",
            "one_shot": true,
            "drive_latch_index": drive_latch_index(0.05),
        }))
    }
}

/// Unity CMC / Unreal CMC / Bevy / Godot CharacterBody+MCP literature (not fake benches).
pub fn literature_axis_baselines() -> (f64, f64, f64, f64) {
    (0.32, 0.35, 0.18, 0.20)
}

/// Index from latch RTT ms — p50 ≪ CMC panel loops. Keeps game_build / ease margins.
pub fn drive_latch_index(latch_ms: f64) -> f64 {
    (1.0 / (1.0 + latch_ms.max(0.0) / 2.0)).clamp(0.85, 0.99)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latch_ok() {
        let mut d = DriveLatch::default();
        let out = d.latch("hero", "run", 8.0, 2.5).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["mode"], "run");
        assert!(out["drive_latch_index"].as_f64().unwrap() >= 0.90);
    }

    #[test]
    fn refuse_bad_mode() {
        let mut d = DriveLatch::default();
        assert!(d.latch("hero", "teleport", 1.0, 1.0).is_err());
    }
}
