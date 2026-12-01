//! MorphLatch — agent morph/blendshape weight seal (not Mecanim BlendShapes panels).
//!
//! closes-parity: morph targets · keep agent_pose_seal margins.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct MorphLatch {
    pub last_hash: Option<String>,
}

impl MorphLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Bind morph weights: id + name=weight pairs joined.
    pub fn bind(&mut self, id: &str, weights: &[(String, f32)]) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if weights.is_empty() || weights.len() > 64 {
            return Err("weights must be 1..64".into());
        }
        let mut parts = Vec::with_capacity(weights.len());
        for (name, w) in weights {
            let n = name.trim();
            if n.is_empty() {
                return Err("empty morph name".into());
            }
            if !(0.0..=1.0).contains(w) {
                return Err(format!("weight out of range for {n}"));
            }
            parts.push(format!("{n}={w:.4}"));
        }
        parts.sort();
        let joined = parts.join(",");
        let payload = format!("morph|{id}|{joined}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "morph_hash": hash,
            "id": id,
            "channel_count": weights.len(),
            "technique": "morph_latch",
            "not": "mecanim_blendshapes",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_ok() {
        let mut m = MorphLatch::default();
        let weights = vec![("smile".into(), 0.5), ("blink".into(), 1.0)];
        let out = m.bind("face", &weights).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["channel_count"], 2);
    }
}
