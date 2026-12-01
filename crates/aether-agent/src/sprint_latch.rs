//! SprintLatch — agent sprint/stamina seal (not UE Sprint / Unity stamina panels).
//!
//! closes-parity: sprint/stamina · extends DriveLatch / DashLatch / BoostLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct SprintLatch {
    pub last_hash: Option<String>,
}

impl SprintLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal sprint: id + gait + stamina_key → hash.
    pub fn seal(&mut self, id: &str, gait: &str, stamina_key: &str) -> Result<Value, String> {
        let id = id.trim();
        let gait = gait.trim().to_ascii_lowercase();
        let stamina_key = stamina_key.trim();
        if id.is_empty() || stamina_key.is_empty() {
            return Err("id and stamina_key required".into());
        }
        if !matches!(gait.as_str(), "walk" | "jog" | "sprint" | "exhaust") {
            return Err("gait must be walk|jog|sprint|exhaust".into());
        }
        let payload = format!("sprint|{id}|{gait}|{stamina_key}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "sprint_hash": hash,
            "id": id,
            "gait": gait,
            "stamina_key": stamina_key,
            "technique": "sprint_latch",
            "not": "ue_sprint_unity_stamina_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut s = SprintLatch::default();
        let out = s.seal("yard_run", "sprint", "stat.stamina").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["gait"], "sprint");
    }
}
