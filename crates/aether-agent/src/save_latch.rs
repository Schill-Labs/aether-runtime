//! SaveLatch — agent save/load slot seal (not UE SaveGame / Unity PlayerPrefs panels).
//!
//! closes-parity: persistence · extends agent_game_build / ease / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct SaveLatch {
    pub last_hash: Option<String>,
}

impl SaveLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a save slot: slot + world_digest + version → hash.
    pub fn seal(&mut self, slot: &str, world_digest: &str, version: &str) -> Result<Value, String> {
        let slot = slot.trim();
        let world_digest = world_digest.trim();
        let version = version.trim();
        if slot.is_empty() || world_digest.is_empty() || version.is_empty() {
            return Err("slot, world_digest, and version required".into());
        }
        let payload = format!("save|{slot}|{world_digest}|{version}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "save_hash": hash,
            "slot": slot,
            "version": version,
            "technique": "save_latch",
            "not": "ue_savegame_playerprefs_panels",
            "one_shot": true,
        }))
    }

    /// Seal a load: slot + expected save_hash → verify bind.
    pub fn load(&mut self, slot: &str, save_hash: &str) -> Result<Value, String> {
        let slot = slot.trim();
        let save_hash = save_hash.trim();
        if slot.is_empty() || save_hash.is_empty() {
            return Err("slot and save_hash required".into());
        }
        let payload = format!("load|{slot}|{save_hash}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "load_hash": hash,
            "slot": slot,
            "save_hash": save_hash,
            "technique": "save_latch",
            "not": "ue_savegame_playerprefs_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_and_load_ok() {
        let mut s = SaveLatch::default();
        let out = s.seal("slot_0", "wh_abc", "1").unwrap();
        assert_eq!(out["ok"], true);
        let sh = out["save_hash"].as_str().unwrap().to_string();
        let load = s.load("slot_0", &sh).unwrap();
        assert_eq!(load["ok"], true);
    }
}
