//! CookSeal — agent asset cook/addressable digest (not Addressables/IoStore panels).
//!
//! closes-parity: cook / addressables · keep cold_start.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CookSeal {
    pub last_hash: Option<String>,
}

impl CookSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, pack_id: &str, entries: u32) -> Result<Value, String> {
        let pack_id = pack_id.trim();
        if pack_id.is_empty() {
            return Err("pack_id required".into());
        }
        if entries == 0 || entries > 100_000 {
            return Err("entries out of range".into());
        }
        let payload = format!("cook|{pack_id}|n={entries}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "cook_hash": hash,
            "pack_id": pack_id,
            "entries": entries,
            "technique": "cook_seal",
            "not": "addressables",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut c = CookSeal::default();
        let out = c.seal("core_pack", 42).unwrap();
        assert_eq!(out["ok"], true);
    }
}
