//! VfxLatch — agent VFX recipe+hash (not Niagara / VFX Graph panels).
//!
//! closes-parity: particles / VFX · extends agent_gen_ops.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct VfxLatch {
    pub last_hash: Option<String>,
}

impl VfxLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn latch(&mut self, cue: &str, count: u32, lifetime_ms: u32) -> Result<Value, String> {
        let cue = cue.trim();
        if cue.is_empty() {
            return Err("cue required".into());
        }
        if count == 0 || count > 50_000 {
            return Err("count out of range".into());
        }
        if lifetime_ms == 0 || lifetime_ms > 60_000 {
            return Err("lifetime_ms out of range".into());
        }
        let payload = format!("vfx|{cue}|n={count}|t={lifetime_ms}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "vfx_hash": hash,
            "cue": cue,
            "count": count,
            "lifetime_ms": lifetime_ms,
            "technique": "vfx_latch",
            "not": "niagara",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latch_ok() {
        let mut v = VfxLatch::default();
        let out = v.latch("spark_burst", 128, 900).unwrap();
        assert_eq!(out["ok"], true);
    }
}
