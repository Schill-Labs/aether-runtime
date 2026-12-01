//! MusicLatch — agent adaptive music stem seal (not Quartz / MetaSounds music panels).
//!
//! closes-parity: adaptive music · keep agent_gen_ops / audio rtt.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct MusicLatch {
    pub last_hash: Option<String>,
}

impl MusicLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Bind stem layers + intensity → seal.
    pub fn bind(&mut self, id: &str, stems: &[String], intensity: f32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if stems.is_empty() || stems.len() > 32 {
            return Err("stems must be 1..32".into());
        }
        if !(0.0..=1.0).contains(&intensity) {
            return Err("intensity must be 0..=1".into());
        }
        for s in stems {
            if s.trim().is_empty() {
                return Err("empty stem name".into());
            }
        }
        let joined = stems.join(",");
        let payload = format!("music|{id}|{joined}|{intensity:.4}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "music_hash": hash,
            "id": id,
            "stem_count": stems.len(),
            "intensity": intensity,
            "technique": "music_latch",
            "not": "quartz_metasounds",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_ok() {
        let mut m = MusicLatch::default();
        let stems = vec!["drums".into(), "bass".into()];
        let out = m.bind("combat", &stems, 0.7).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["stem_count"], 2);
    }
}
