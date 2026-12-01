//! TrapLatch — agent trap/place seal (not UE/Unity trap panels).
//!
//! closes-parity: trap · extends PlantLatch / StealthLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct TrapLatch {
    pub last_hash: Option<String>,
}

impl TrapLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal trap: id + kind + arm → hash.
    pub fn seal(&mut self, id: &str, kind: &str, arm: &str) -> Result<Value, String> {
        let id = id.trim();
        let kind = kind.trim().to_ascii_lowercase();
        let arm = arm.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(kind.as_str(), "mine" | "snare" | "claymore") {
            return Err("kind must be mine|snare|claymore".into());
        }
        if !matches!(arm.as_str(), "instant" | "delay" | "trip") {
            return Err("arm must be instant|delay|trip".into());
        }
        let payload = format!("trap|{id}|{kind}|{arm}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "trap_hash": hash,
            "id": id,
            "kind": kind,
            "arm": arm,
            "technique": "trap_latch",
            "not": "ue_unity_trap_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = TrapLatch::default();
        let out = b.seal("door_trap", "claymore", "trip").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["kind"], "claymore");
        assert!(out["trap_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_trap_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = TrapLatch::default();
        assert!(b.seal("", "claymore", "trip").is_err());
        assert!(b.seal("x", "grenade", "trip").is_err());
        assert!(b.seal("x", "claymore", "remote").is_err());
    }
}
