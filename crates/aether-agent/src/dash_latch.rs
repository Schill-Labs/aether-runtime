//! DashLatch — agent dash/dodge seal (not UE Dash / Unity dodge panels).
//!
//! closes-parity: dash/dodge · extends DriveLatch / ParryLatch / ComboLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct DashLatch {
    pub last_hash: Option<String>,
}

impl DashLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a dash: id + direction + i_frames_ms → hash.
    pub fn seal(&mut self, id: &str, direction: &str, i_frames_ms: u32) -> Result<Value, String> {
        let id = id.trim();
        let direction = direction.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(
            direction.as_str(),
            "forward" | "back" | "left" | "right" | "up"
        ) {
            return Err("direction must be forward|back|left|right|up".into());
        }
        if i_frames_ms > 1000 {
            return Err("i_frames_ms must be 0..=1000".into());
        }
        let payload = format!("dash|{id}|{direction}|{i_frames_ms}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "dash_hash": hash,
            "id": id,
            "direction": direction,
            "i_frames_ms": i_frames_ms,
            "technique": "dash_latch",
            "not": "ue_dash_unity_dodge_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut d = DashLatch::default();
        let out = d.seal("yard_roll", "forward", 200).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["direction"], "forward");
    }
}
