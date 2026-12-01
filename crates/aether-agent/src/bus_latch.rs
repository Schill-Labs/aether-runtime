//! BusLatch — agent audio bus mix seal (not AudioMixer / MetaSounds panels).
//!
//! closes-parity: buses / mix · keep agent_rtt.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct BusLatch {
    pub last_hash: Option<String>,
}

impl BusLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn latch(&mut self, bus: &str, gain_db: f32) -> Result<Value, String> {
        let bus = bus.trim();
        if bus.is_empty() {
            return Err("bus required".into());
        }
        if !(-60.0..=12.0).contains(&gain_db) {
            return Err("gain_db out of range".into());
        }
        let payload = format!("bus|{bus}|g={gain_db:.3}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "bus_hash": hash,
            "bus": bus,
            "gain_db": gain_db,
            "technique": "bus_latch",
            "not": "audio_mixer",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latch_ok() {
        let mut b = BusLatch::default();
        let out = b.latch("sfx", -3.0).unwrap();
        assert_eq!(out["ok"], true);
    }
}
