//! LocaleLatch — agent string table bind+hash (not TextMeshPro / localization panels).
//!
//! closes-parity: text/localization · keep digest_world_memory / observe tokens.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct LocaleLatch {
    pub last_hash: Option<String>,
}

impl LocaleLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Bind locale id + key=value pairs (sorted) → seal.
    pub fn bind(&mut self, locale: &str, entries: &[(String, String)]) -> Result<Value, String> {
        let locale = locale.trim();
        if locale.is_empty() {
            return Err("locale required".into());
        }
        if entries.is_empty() || entries.len() > 512 {
            return Err("entries must be 1..512".into());
        }
        let mut parts = Vec::with_capacity(entries.len());
        for (k, v) in entries {
            let k = k.trim();
            if k.is_empty() {
                return Err("empty key".into());
            }
            parts.push(format!("{k}={}", v.trim()));
        }
        parts.sort();
        let joined = parts.join("\n");
        let payload = format!("locale|{locale}|{joined}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "locale_hash": hash,
            "locale": locale,
            "entry_count": entries.len(),
            "technique": "locale_latch",
            "not": "tmp_localization_panel",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_ok() {
        let mut l = LocaleLatch::default();
        let entries = vec![("ui.start".into(), "Start".into()), ("ui.quit".into(), "Quit".into())];
        let out = l.bind("en", &entries).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["entry_count"], 2);
    }
}
