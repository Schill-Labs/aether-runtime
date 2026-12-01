//! CueSeal — procedural audio cue recipe→hash (not MetaSounds panels).
//!
//! closes-parity: procedural / DSP cues · extends agent_gen_ops.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CueSeal {
    pub last_hash: Option<String>,
}

impl CueSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, cue_id: &str, freq_hz: f32, dur_ms: u32) -> Result<Value, String> {
        let cue_id = cue_id.trim();
        if cue_id.is_empty() {
            return Err("cue_id required".into());
        }
        if !(20.0..=20000.0).contains(&freq_hz) {
            return Err("freq_hz out of audible range".into());
        }
        if dur_ms == 0 || dur_ms > 60_000 {
            return Err("dur_ms out of range".into());
        }
        let payload = format!("cue|{cue_id}|f={freq_hz:.2}|d={dur_ms}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "cue_hash": hash,
            "cue_id": cue_id,
            "freq_hz": freq_hz,
            "dur_ms": dur_ms,
            "technique": "cue_seal",
            "not": "metasounds",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut c = CueSeal::default();
        let out = c.seal("blip", 880.0, 120).unwrap();
        assert_eq!(out["ok"], true);
    }

    #[test]
    fn refuse_bad_freq() {
        let mut c = CueSeal::default();
        assert!(c.seal("x", 5.0, 100).is_err());
    }
}
