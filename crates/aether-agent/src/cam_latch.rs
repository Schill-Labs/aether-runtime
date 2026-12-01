//! CamLatch — agent cinematic camera seal (not Sequencer camera rails / Cinemachine panels).
//!
//! closes-parity: cinematic camera · extends AAA assist / BeatTrack / ease.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CamLatch {
    pub last_hash: Option<String>,
}

impl CamLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Bind a camera shot: id + mode + look_at → seal.
    pub fn bind(&mut self, id: &str, mode: &str, look_at: &str) -> Result<Value, String> {
        let id = id.trim();
        let mode = mode.trim().to_ascii_lowercase();
        let look_at = look_at.trim();
        if id.is_empty() || look_at.is_empty() {
            return Err("id and look_at required".into());
        }
        if !matches!(
            mode.as_str(),
            "orbit" | "follow" | "fixed" | "dolly" | "shake"
        ) {
            return Err("mode must be orbit|follow|fixed|dolly|shake".into());
        }
        let payload = format!("cam|{id}|{mode}|{look_at}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "cam_hash": hash,
            "id": id,
            "mode": mode,
            "look_at": look_at,
            "technique": "cam_latch",
            "not": "sequencer_cinemachine_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_ok() {
        let mut c = CamLatch::default();
        let out = c.bind("hero_orbit", "orbit", "player").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["mode"], "orbit");
    }
}
