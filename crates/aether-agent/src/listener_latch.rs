//! ListenerLatch — agent 3D listener/attenuation seal (not AudioSource panels).
//!
//! closes-parity: spatial audio · keep agent_rtt / audible path optional.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ListenerLatch {
    pub last_hash: Option<String>,
}

impl ListenerLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Bind listener pose + max distance → seal.
    pub fn bind(
        &mut self,
        id: &str,
        x: f32,
        y: f32,
        z: f32,
        max_distance: f32,
    ) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        for v in [x, y, z, max_distance] {
            if !v.is_finite() {
                return Err("pose/distance must be finite".into());
            }
        }
        if !(max_distance > 0.0 && max_distance <= 10_000.0) {
            return Err("max_distance must be (0,10000]".into());
        }
        let payload = format!("listener|{id}|{x:.4}|{y:.4}|{z:.4}|{max_distance:.4}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "listener_hash": hash,
            "id": id,
            "max_distance": max_distance,
            "technique": "listener_latch",
            "not": "unity_audiosource_atten",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_ok() {
        let mut l = ListenerLatch::default();
        let out = l.bind("ear", 0.0, 1.6, 0.0, 48.0).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["max_distance"], 48.0);
    }
}
