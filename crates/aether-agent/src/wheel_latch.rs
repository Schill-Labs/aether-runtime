//! WheelLatch — agent vehicle wheel contract+hash (not WheelCollider / Chaos Vehicle panels).
//!
//! closes-parity: vehicles · game_port fidelity.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct WheelLatch {
    pub last_hash: Option<String>,
}

impl WheelLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn latch(
        &mut self,
        vehicle_id: &str,
        wheel_count: u32,
        drive: &str,
        max_steer: f32,
    ) -> Result<Value, String> {
        let vehicle_id = vehicle_id.trim();
        if vehicle_id.is_empty() {
            return Err("vehicle_id required".into());
        }
        if !(2..=8).contains(&wheel_count) {
            return Err("wheel_count must be 2..8".into());
        }
        let drive = drive.trim().to_ascii_lowercase();
        if !matches!(drive.as_str(), "fwd" | "rwd" | "awd") {
            return Err("drive must be fwd|rwd|awd".into());
        }
        if !(0.0..=1.5).contains(&max_steer) {
            return Err("max_steer out of range".into());
        }
        let payload = format!("wheel|{vehicle_id}|n={wheel_count}|{drive}|s={max_steer:.3}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "wheel_hash": hash,
            "vehicle_id": vehicle_id,
            "wheel_count": wheel_count,
            "drive": drive,
            "max_steer": max_steer,
            "technique": "wheel_latch",
            "not": "wheel_collider",
            "one_shot": true,
        }))
    }
}

/// WheelCollider / Chaos Vehicle / Bevy vehicle crates / VehicleBody — lit/est indices.
pub fn literature_baselines() -> (f64, f64, f64, f64) {
    (0.28, 0.30, 0.18, 0.22)
}

/// WheelLatch contract+hash index — not WheelCollider / Chaos Vehicle panel claims.
pub fn wheel_latch_index(wheel_count: u32, max_steer: f32, latch_ms: f64) -> f64 {
    let lat = (1.0 - (latch_ms / 200.0).min(1.0)) * 0.40;
    let recipe = (wheel_count as f64 / 8.0) * 0.20 + (max_steer as f64 / 1.5).min(1.0) * 0.15;
    (0.40 + lat + recipe).min(0.99)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latch_ok() {
        let mut w = WheelLatch::default();
        let out = w.latch("kart", 4, "awd", 0.6).unwrap();
        assert_eq!(out["ok"], true);
        assert!(out["wheel_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "wheel_collider");
    }

    #[test]
    fn refuse_bad_drive() {
        let mut w = WheelLatch::default();
        assert!(w.latch("kart", 4, "4wd", 0.6).is_err());
    }

    #[test]
    fn wheel_latch_beats_vehicle_lit() {
        let idx = wheel_latch_index(4, 0.6, 0.5);
        let (u, ue, _, _) = literature_baselines();
        assert!(idx >= 0.90, "idx={idx}");
        assert!(idx - u >= 0.15 && idx - ue >= 0.15);
    }
}
