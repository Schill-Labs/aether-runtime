//! SpectateLatch — agent spectate/observe seal (not UE Spectate / Unity spectator panels).
//!
//! closes-parity: spectate · extends CamLatch / ReplayLatch / MatchLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct SpectateLatch {
    pub last_hash: Option<String>,
}

impl SpectateLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal spectate: id + target_key + mode → hash.
    pub fn seal(&mut self, id: &str, target_key: &str, mode: &str) -> Result<Value, String> {
        let id = id.trim();
        let target_key = target_key.trim();
        let mode = mode.trim().to_ascii_lowercase();
        if id.is_empty() || target_key.is_empty() {
            return Err("id and target_key required".into());
        }
        if !matches!(mode.as_str(), "follow" | "free" | "director" | "killcam") {
            return Err("mode must be follow|free|director|killcam".into());
        }
        let payload = format!("spectate|{id}|{target_key}|{mode}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "spectate_hash": hash,
            "id": id,
            "target_key": target_key,
            "mode": mode,
            "technique": "spectate_latch",
            "not": "ue_spectate_unity_spectator_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut s = SpectateLatch::default();
        let out = s.seal("yard_cam", "player.1", "follow").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["mode"], "follow");
        assert!(out["spectate_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_spectate_unity_spectator_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut s = SpectateLatch::default();
        assert!(s.seal("", "player.1", "follow").is_err());
        assert!(s.seal("cam", "player.1", "orbit").is_err());
    }
}
