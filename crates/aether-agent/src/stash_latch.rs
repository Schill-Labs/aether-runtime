//! StashLatch — agent stash/bank storage seal (not UE Inventory bank / Unity stash panels).
//!
//! closes-parity: stash/bank storage · extends InvLatch / SaveLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct StashLatch {
    pub last_hash: Option<String>,
}

impl StashLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a stash: owner + slots + items CSV → hash.
    pub fn seal(&mut self, owner: &str, slots: u32, items: &str) -> Result<Value, String> {
        let owner = owner.trim();
        let items = items.trim();
        if owner.is_empty() {
            return Err("owner required".into());
        }
        if !(1..=10_000).contains(&slots) {
            return Err("slots must be 1..=10000".into());
        }
        let payload = format!("stash|{owner}|{slots}|{items}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "stash_hash": hash,
            "owner": owner,
            "slots": slots,
            "technique": "stash_latch",
            "not": "ue_unity_stash_bank_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut s = StashLatch::default();
        let out = s.seal("player", 48, "orb,key").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["slots"], 48);
    }
}
