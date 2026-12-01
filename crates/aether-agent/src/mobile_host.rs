//! MobileHost — agent mobile host package seal (not Unity mobile player / UE mobile packaging UI).
//!
//! closes-parity: mobile platform SKU · extends host_pack / cold_start. Wave 4.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct MobileHost {
    pub last_hash: Option<String>,
}

impl MobileHost {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal mobile host recipe: os + abi + version.
    pub fn seal(&mut self, os: &str, abi: &str, version: &str) -> Result<Value, String> {
        let os = os.trim().to_ascii_lowercase();
        let abi = abi.trim().to_ascii_lowercase();
        let version = version.trim();
        if !matches!(os.as_str(), "android" | "ios") {
            return Err("os must be android|ios".into());
        }
        if !matches!(abi.as_str(), "arm64" | "x86_64" | "universal") {
            return Err("abi must be arm64|x86_64|universal".into());
        }
        if version.is_empty() {
            return Err("version required".into());
        }
        let payload = format!("mobile_host|{os}|{abi}|{version}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "mobile_host_hash": hash,
            "os": os,
            "abi": abi,
            "version": version,
            "technique": "mobile_host",
            "not": "unity_mobile_ue_package",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut m = MobileHost::default();
        let out = m.seal("android", "arm64", "0.1.0").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["os"], "android");
    }
}
