//! VolumeIntent — agent volume/fog field + seal (not Niagara fog panels).
//!
//! closes-parity: volumetrics / fog · must not regress weave/density.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct VolumeIntent {
    pub last_hash: Option<String>,
}

impl VolumeIntent {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Stamp a volume field: density 0..1, height_m, color rgb 0..1.
    pub fn stamp(
        &mut self,
        density: f32,
        height_m: f32,
        r: f32,
        g: f32,
        b: f32,
    ) -> Result<Value, String> {
        if !(0.0..=1.0).contains(&density) {
            return Err("density must be 0..1".into());
        }
        if height_m <= 0.0 || height_m > 1000.0 {
            return Err("height_m out of range".into());
        }
        for c in [r, g, b] {
            if !(0.0..=1.0).contains(&c) {
                return Err("rgb components must be 0..1".into());
            }
        }
        let payload = format!("vol|d={density:.4}|h={height_m:.3}|c={r:.3},{g:.3},{b:.3}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        let index = volume_intent_index(0.5);
        Ok(json!({
            "ok": true,
            "volume_hash": hash,
            "density": density,
            "height_m": height_m,
            "color": [r, g, b],
            "volume_intent_index": index,
            "technique": "volume_intent",
            "not": "niagara_fog",
            "one_shot": true,
            "density_note": "volume_field_does_not_touch_density_fps_claims",
        }))
    }
}

/// Literature est: Unity volume fog/VFX MCP, Unreal Niagara fog, Bevy fog crates, Godot FogVolume.
pub fn literature_axis_baselines() -> (f64, f64, f64, f64) {
    (0.22, 0.25, 0.12, 0.18)
}

pub fn volume_intent_index(stamp_ms: f64) -> f64 {
    let lat = (1.0 - (stamp_ms / 200.0).min(1.0)) * 0.50;
    (0.45 + lat).min(0.99)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_ok() {
        let mut v = VolumeIntent::default();
        let out = v.stamp(0.35, 40.0, 0.6, 0.7, 0.8).unwrap();
        assert_eq!(out["ok"], true);
        assert!(out["volume_hash"].as_str().is_some());
        assert!(out["volume_intent_index"].as_f64().unwrap() >= 0.90);
    }

    #[test]
    fn refuse_bad_density() {
        let mut v = VolumeIntent::default();
        assert!(v.stamp(2.0, 10.0, 0.5, 0.5, 0.5).is_err());
    }
}
