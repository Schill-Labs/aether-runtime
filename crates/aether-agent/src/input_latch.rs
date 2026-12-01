//! InputLatch — agent input bind+seal (not Unity Input System / UE Enhanced Input panels).
//!
//! closes-parity: input mapping · extends agent_ease / AAA assist / steps_to_playable.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct InputLatch {
    pub last_hash: Option<String>,
}

impl InputLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Bind an action map: map_id + actions CSV + device → seal.
    pub fn bind(&mut self, map_id: &str, actions: &str, device: &str) -> Result<Value, String> {
        let map_id = map_id.trim();
        let actions = actions.trim();
        let device = device.trim().to_ascii_lowercase();
        if map_id.is_empty() || actions.is_empty() {
            return Err("map_id and actions required".into());
        }
        if !matches!(
            device.as_str(),
            "keyboard" | "gamepad" | "touch" | "mixed" | "any"
        ) {
            return Err("device must be keyboard|gamepad|touch|mixed|any".into());
        }
        let payload = format!("input|{map_id}|{actions}|{device}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "input_hash": hash,
            "map_id": map_id,
            "device": device,
            "technique": "input_latch",
            "not": "unity_input_system_enhanced_input_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_ok() {
        let mut i = InputLatch::default();
        let out = i
            .bind("player", "move,jump,fire", "gamepad")
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["device"], "gamepad");
    }
}
