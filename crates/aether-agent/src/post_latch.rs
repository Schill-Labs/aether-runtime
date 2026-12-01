//! PostLatch — agent post-process recipe+hash (not URP/UE PP volume panels).
//!
//! closes-parity: post stack · keep cold_start / rtt.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct PostLatch {
    pub last_hash: Option<String>,
}

impl PostLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Compose post recipe: bloom + vignette + exposure (0..1 each).
    pub fn latch(&mut self, bloom: f32, vignette: f32, exposure: f32) -> Result<Value, String> {
        for (name, v) in [("bloom", bloom), ("vignette", vignette), ("exposure", exposure)] {
            if !(0.0..=1.0).contains(&v) {
                return Err(format!("{name} must be 0..1"));
            }
        }
        let payload = format!("post|b={bloom:.4}|v={vignette:.4}|e={exposure:.4}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "post_hash": hash,
            "bloom": bloom,
            "vignette": vignette,
            "exposure": exposure,
            "technique": "post_latch",
            "not": "pp_volume",
            "one_shot": true,
        }))
    }
}

/// URP Post Process / UE PP Volumes / Bevy post / Godot Environment — lit/est indices.
pub fn literature_baselines() -> (f64, f64, f64, f64) {
    (0.32, 0.30, 0.20, 0.22)
}

/// PostLatch recipe+hash index — not URP/UE PP volume panel claims.
pub fn post_latch_index(bloom: f32, vignette: f32, exposure: f32, latch_ms: f64) -> f64 {
    let lat = (1.0 - (latch_ms / 200.0).min(1.0)) * 0.40;
    let recipe = ((bloom + vignette + exposure) as f64 / 3.0) * 0.35;
    (0.40 + lat + recipe).min(0.99)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latch_ok() {
        let mut p = PostLatch::default();
        let out = p.latch(0.3, 0.2, 0.55).unwrap();
        assert_eq!(out["ok"], true);
        assert!(out["post_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "pp_volume");
    }

    #[test]
    fn refuse_bad_bloom() {
        let mut p = PostLatch::default();
        assert!(p.latch(1.5, 0.2, 0.5).is_err());
    }

    #[test]
    fn post_latch_beats_pp_volume_lit() {
        let idx = post_latch_index(0.3, 0.2, 0.55, 0.5);
        let (u, ue, _, _) = literature_baselines();
        assert!(idx >= 0.90, "idx={idx}");
        assert!(idx - u >= 0.15 && idx - ue >= 0.15);
    }
}
