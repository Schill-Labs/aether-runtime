//! SliceGate — AAA vertical-slice acceptance seal (not UTF/Gauntlet assert panels).
//!
//! closes-parity: playable acceptance · extends playtest_critic / game_build / check_goal.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct SliceGate {
    pub last_hash: Option<String>,
}

impl SliceGate {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal slice acceptance: title + goal_ok + critic_ok + digest_budget.
    pub fn accept(
        &mut self,
        title: &str,
        goal_ok: bool,
        critic_ok: bool,
        digest_budget: u32,
    ) -> Result<Value, String> {
        let title = title.trim();
        if title.is_empty() {
            return Err("title required".into());
        }
        if digest_budget == 0 || digest_budget > 100_000 {
            return Err("digest_budget must be 1..100000".into());
        }
        if !(goal_ok && critic_ok) {
            return Err("slice not accepted: goal_ok and critic_ok required".into());
        }
        let payload = format!("slice|{title}|1|1|{digest_budget}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "slice_hash": hash,
            "title": title,
            "accepted": true,
            "digest_budget": digest_budget,
            "technique": "slice_gate",
            "not": "utf_gauntlet_panels",
            "one_shot": true,
            "aaa_easy": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_ok() {
        let mut s = SliceGate::default();
        let out = s.accept("Neon Yard", true, true, 4096).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["accepted"], true);
    }

    #[test]
    fn reject_without_gates() {
        let mut s = SliceGate::default();
        assert!(s.accept("Neon Yard", true, false, 4096).is_err());
    }
}
