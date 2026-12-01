//! WaveLatch — agent encounter wave seal (not UE Wave Spawner / Unity wave panels).
//!
//! closes-parity: encounter waves · extends AiLatch / Spawn / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct WaveLatch {
    pub last_hash: Option<String>,
}

impl WaveLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a wave: id + spawns CSV + index → hash.
    pub fn seal(&mut self, id: &str, spawns: &str, index: u16) -> Result<Value, String> {
        let id = id.trim();
        let spawns = spawns.trim();
        if id.is_empty() || spawns.is_empty() {
            return Err("id and spawns required".into());
        }
        let payload = format!("wave|{id}|{spawns}|{index}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "wave_hash": hash,
            "id": id,
            "index": index,
            "technique": "wave_latch",
            "not": "ue_wave_spawner_unity_wave_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut w = WaveLatch::default();
        let out = w.seal("yard_rush", "grunt:4,elite:1", 3).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["index"], 3);
        assert!(out["wave_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_wave_spawner_unity_wave_panels");
    }

    #[test]
    fn refuse_empty() {
        let mut w = WaveLatch::default();
        assert!(w.seal("", "grunt:1", 0).is_err());
        assert!(w.seal("w", "", 0).is_err());
    }
}
