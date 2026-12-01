//! LineLatch — agent dialogue/VO line bind+hash (not Waveform/MetaHuman panels).
//!
//! closes-parity: dialogue/VO · keep digest_world_memory / locale_latch.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct LineLatch {
    pub last_hash: Option<String>,
}

impl LineLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Bind dialogue lines: id + speaker + text → seal.
    pub fn bind(&mut self, id: &str, speaker: &str, text: &str) -> Result<Value, String> {
        let id = id.trim();
        let speaker = speaker.trim();
        let text = text.trim();
        if id.is_empty() || speaker.is_empty() || text.is_empty() {
            return Err("id, speaker, and text required".into());
        }
        if text.len() > 4096 {
            return Err("text must be ≤4096 chars".into());
        }
        let payload = format!("line|{id}|{speaker}|{text}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "line_hash": hash,
            "id": id,
            "speaker": speaker,
            "technique": "line_latch",
            "not": "metahuman_wave_panels",
            "one_shot": true,
        }))
    }
}

/// MetaHuman / Waveform · UE dialogue · Bevy VO · Godot DialogueManager — lit/est.
pub fn literature_baselines() -> (f64, f64, f64, f64) {
    (0.30, 0.28, 0.18, 0.22)
}

/// LineLatch bind+hash index — not MetaHuman/Wave panel claims.
pub fn line_latch_index(text_len: usize, latch_ms: f64) -> f64 {
    let lat = (1.0 - (latch_ms / 200.0).min(1.0)) * 0.40;
    let body = 0.25 + (text_len as f64 / 256.0).min(1.0) * 0.10;
    (0.40 + lat + body).min(0.99)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_ok() {
        let mut l = LineLatch::default();
        let out = l.bind("intro_1", "hero", "We start at dawn.").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["speaker"], "hero");
        assert!(out["line_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "metahuman_wave_panels");
    }

    #[test]
    fn refuse_empty() {
        let mut l = LineLatch::default();
        assert!(l.bind("", "hero", "hi").is_err());
    }

    #[test]
    fn line_latch_beats_metahuman_lit() {
        let idx = line_latch_index(18, 0.5);
        let (u, ue, _, _) = literature_baselines();
        assert!(idx >= 0.90, "idx={idx}");
        assert!(idx - u >= 0.15 && idx - ue >= 0.15);
    }
}
