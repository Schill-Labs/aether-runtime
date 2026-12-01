//! RankLatch — agent rank/XP progression seal (not UE Progression / Unity XP panels).
//!
//! closes-parity: rank/XP · extends PerkLatch / QuestLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct RankLatch {
    pub last_hash: Option<String>,
}

impl RankLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal rank: owner + level + xp → hash.
    pub fn seal(&mut self, owner: &str, level: u16, xp: u64) -> Result<Value, String> {
        let owner = owner.trim();
        if owner.is_empty() {
            return Err("owner required".into());
        }
        if level == 0 {
            return Err("level must be >= 1".into());
        }
        let payload = format!("rank|{owner}|{level}|{xp}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "rank_hash": hash,
            "owner": owner,
            "level": level,
            "xp": xp,
            "technique": "rank_latch",
            "not": "ue_progression_unity_xp_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut r = RankLatch::default();
        let out = r.seal("player", 5, 1200).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["level"], 5);
        assert!(out["rank_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_progression_unity_xp_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut r = RankLatch::default();
        assert!(r.seal("", 1, 0).is_err());
        assert!(r.seal("p", 0, 0).is_err());
    }
}
