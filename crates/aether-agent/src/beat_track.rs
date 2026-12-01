//! BeatTrack — agent timeline/sequencer seal (not Timeline/Sequencer panels).
//!
//! closes-parity: Sequencer / Timeline · extends steps_to_playable.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct BeatTrack {
    pub last_hash: Option<String>,
}

impl BeatTrack {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a beat track: bpm + beat_count.
    pub fn seal(&mut self, track_id: &str, bpm: f32, beats: u32) -> Result<Value, String> {
        let track_id = track_id.trim();
        if track_id.is_empty() {
            return Err("track_id required".into());
        }
        if !(30.0..=300.0).contains(&bpm) {
            return Err("bpm out of range".into());
        }
        if beats == 0 || beats > 10_000 {
            return Err("beats out of range".into());
        }
        let payload = format!("beat|{track_id}|bpm={bpm:.2}|n={beats}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "beat_hash": hash,
            "track_id": track_id,
            "bpm": bpm,
            "beats": beats,
            "technique": "beat_track",
            "not": "sequencer",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = BeatTrack::default();
        let out = b.seal("intro", 120.0, 16).unwrap();
        assert_eq!(out["ok"], true);
    }
}
