//! LoadLatch — agent loading screen seal (not UE Loading Screen / Unity splash panels).
//!
//! closes-parity: loading UX · extends CookSeal / ZoneLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct LoadLatch {
    pub last_hash: Option<String>,
}

impl LoadLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a load screen: id + tips CSV + style → hash.
    pub fn seal(&mut self, id: &str, tips: &str, style: &str) -> Result<Value, String> {
        let id = id.trim();
        let tips = tips.trim();
        let style = style.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(style.as_str(), "bar" | "spinner" | "cinematic" | "minimal") {
            return Err("style must be bar|spinner|cinematic|minimal".into());
        }
        let payload = format!("load|{id}|{tips}|{style}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "load_hash": hash,
            "id": id,
            "style": style,
            "technique": "load_latch",
            "not": "ue_loading_unity_splash_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut l = LoadLatch::default();
        let out = l.seal("boot", "tip_move,tip_ping", "minimal").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["style"], "minimal");
    }
}
