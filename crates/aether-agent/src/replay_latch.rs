//! ReplayLatch — agent demo/replay seal (not UE DemoNet / Unity Recorder panels).
//!
//! closes-parity: replay/demos · extends CAL / PlaytestCritic / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ReplayLatch {
    pub last_hash: Option<String>,
}

impl ReplayLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a replay: id + tick_range + checksum → hash.
    pub fn seal(
        &mut self,
        id: &str,
        tick_start: u64,
        tick_end: u64,
        checksum: &str,
    ) -> Result<Value, String> {
        let id = id.trim();
        let checksum = checksum.trim();
        if id.is_empty() || checksum.is_empty() {
            return Err("id and checksum required".into());
        }
        if tick_end < tick_start {
            return Err("tick_end must be >= tick_start".into());
        }
        let payload = format!("replay|{id}|{tick_start}|{tick_end}|{checksum}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "replay_hash": hash,
            "id": id,
            "tick_start": tick_start,
            "tick_end": tick_end,
            "technique": "replay_latch",
            "not": "ue_demonet_unity_recorder_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut r = ReplayLatch::default();
        let out = r.seal("run_1", 0, 1200, "ck_abc").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["tick_end"], 1200);
    }
}
