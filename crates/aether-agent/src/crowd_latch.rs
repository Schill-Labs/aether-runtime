//! CrowdLatch — agent crowd/NPC density seal (not UE Mass Crowd / Unity crowd panels).
//!
//! closes-parity: crowd simulation · extends AiLatch / EcsPack / density axes.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CrowdLatch {
    pub last_hash: Option<String>,
}

impl CrowdLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a crowd: zone + count + habit → hash.
    pub fn seal(&mut self, zone: &str, count: u32, habit: &str) -> Result<Value, String> {
        let zone = zone.trim();
        let habit = habit.trim().to_ascii_lowercase();
        if zone.is_empty() {
            return Err("zone required".into());
        }
        if !(1..=10_000).contains(&count) {
            return Err("count must be 1..=10000".into());
        }
        if !matches!(habit.as_str(), "wander" | "gather" | "flee" | "cheer" | "work") {
            return Err("habit must be wander|gather|flee|cheer|work".into());
        }
        let payload = format!("crowd|{zone}|{count}|{habit}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "crowd_hash": hash,
            "zone": zone,
            "count": count,
            "habit": habit,
            "technique": "crowd_latch",
            "not": "ue_mass_unity_crowd_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut c = CrowdLatch::default();
        let out = c.seal("plaza", 200, "wander").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["count"], 200);
    }
}
