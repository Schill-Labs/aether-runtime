//! ReconLatch — agent recon sweep seal (not UE/Unity recon panels).
//!
//! closes-parity: recon · extends ScanLatch / StealthLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ReconLatch {
    pub last_hash: Option<String>,
}

impl ReconLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal recon: id + path + stealth → hash.
    pub fn seal(&mut self, id: &str, path: &str, stealth: &str) -> Result<Value, String> {
        let id = id.trim();
        let path = path.trim().to_ascii_lowercase();
        let stealth = stealth.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(path.as_str(), "loop" | "spoke" | "ridge") {
            return Err("path must be loop|spoke|ridge".into());
        }
        if !matches!(stealth.as_str(), "ghost" | "quiet" | "open") {
            return Err("stealth must be ghost|quiet|open".into());
        }
        let payload = format!("recon|{id}|{path}|{stealth}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "recon_hash": hash,
            "id": id,
            "path": path,
            "stealth": stealth,
            "technique": "recon_latch",
            "not": "ue_unity_recon_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = ReconLatch::default();
        let out = b.seal("sector_a", "loop", "ghost").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["path"], "loop");
        assert!(out["recon_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_recon_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = ReconLatch::default();
        assert!(b.seal("", "loop", "ghost").is_err());
        assert!(b.seal("x", "zigzag", "ghost").is_err());
        assert!(b.seal("x", "loop", "loud").is_err());
    }
}
