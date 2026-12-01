//! ContentWeave — one-shot art/audio/VFX/UI bind batch (not per-panel GenOps babysit).
//!
//! closes-parity: AAA content batch · extends assist_apply / gen_ops / aaa_easy.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ContentWeave {
    pub last_hash: Option<String>,
}

impl ContentWeave {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Weave content channels into one seal for a title.
    pub fn weave(&mut self, title: &str, channels: &[String]) -> Result<Value, String> {
        let title = title.trim();
        if title.is_empty() {
            return Err("title required".into());
        }
        if channels.is_empty() || channels.len() > 16 {
            return Err("channels must be 1..16".into());
        }
        let allowed = ["art", "audio", "vfx", "ui", "sfx", "music", "hud"];
        let mut ch = Vec::new();
        for c in channels {
            let c = c.trim().to_ascii_lowercase();
            if c.is_empty() {
                return Err("empty channel".into());
            }
            if !allowed.contains(&c.as_str()) {
                return Err(format!("unknown channel {c}"));
            }
            ch.push(c);
        }
        ch.sort();
        ch.dedup();
        let joined = ch.join(",");
        let payload = format!("content_weave|{title}|{joined}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "weave_hash": hash,
            "title": title,
            "channels": ch,
            "technique": "content_weave",
            "not": "per_panel_genops",
            "one_shot": true,
            "aaa_easy": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weave_ok() {
        let mut w = ContentWeave::default();
        let ch = vec!["art".into(), "audio".into(), "vfx".into(), "ui".into()];
        let out = w.weave("Neon Yard", &ch).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["channels"].as_array().unwrap().len(), 4);
    }
}
