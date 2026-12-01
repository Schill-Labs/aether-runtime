//! HostSeal — headless ToolRuntime host digest (not dedicated-server UE panels).
//!
//! closes-parity: dedicated / headless host · keep cold_start / soak.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct HostSeal {
    pub last_hash: Option<String>,
}

impl HostSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a headless host profile: tick_hz + max_entities.
    pub fn seal(&mut self, tick_hz: u32, max_entities: u32) -> Result<Value, String> {
        if !(1..=240).contains(&tick_hz) {
            return Err("tick_hz must be 1..240".into());
        }
        if max_entities == 0 || max_entities > 1_000_000 {
            return Err("max_entities out of range".into());
        }
        let payload = format!("host|hz={tick_hz}|n={max_entities}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "host_hash": hash,
            "tick_hz": tick_hz,
            "max_entities": max_entities,
            "headless": true,
            "technique": "host_seal",
            "not": "ue_dedicated",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut h = HostSeal::default();
        let out = h.seal(60, 10_000).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["headless"], true);
    }

    #[test]
    fn refuse_zero_hz() {
        let mut h = HostSeal::default();
        assert!(h.seal(0, 100).is_err());
    }
}
