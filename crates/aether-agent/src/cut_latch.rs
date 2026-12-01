//! CutLatch — agent cutscene/sequence seal (not Sequencer / Timeline director panels).
//!
//! closes-parity: cinematic sequences · extends BeatTrack / CamLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CutLatch {
    pub last_hash: Option<String>,
}

impl CutLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a cutscene: id + beats CSV + cam_hash → hash.
    pub fn seal(&mut self, id: &str, beats: &str, cam_hash: &str) -> Result<Value, String> {
        let id = id.trim();
        let beats = beats.trim();
        let cam_hash = cam_hash.trim();
        if id.is_empty() || beats.is_empty() {
            return Err("id and beats required".into());
        }
        let payload = format!("cut|{id}|{beats}|{cam_hash}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "cut_hash": hash,
            "id": id,
            "cam_hash": cam_hash,
            "technique": "cut_latch",
            "not": "sequencer_timeline_director_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut c = CutLatch::default();
        let out = c.seal("intro", "fade_in,line_1,orbit", "cam_abc").unwrap();
        assert_eq!(out["ok"], true);
        assert!(out["cut_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "sequencer_timeline_director_panels");
    }

    #[test]
    fn refuse_empty() {
        let mut c = CutLatch::default();
        assert!(c.seal("", "fade", "cam").is_err());
    }
}
