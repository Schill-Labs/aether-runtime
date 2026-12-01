//! InvLatch — agent inventory/loadout seal (not UE Inventory Framework / Unity Inventory panels).
//!
//! closes-parity: inventory systems · extends AAA assist / QuestLatch / ease.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct InvLatch {
    pub last_hash: Option<String>,
}

impl InvLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal inventory: owner + items CSV + capacity → hash.
    pub fn seal(&mut self, owner: &str, items: &str, capacity: u32) -> Result<Value, String> {
        let owner = owner.trim();
        let items = items.trim();
        if owner.is_empty() || items.is_empty() {
            return Err("owner and items required".into());
        }
        if capacity == 0 {
            return Err("capacity must be > 0".into());
        }
        let payload = format!("inv|{owner}|{items}|{capacity}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "inv_hash": hash,
            "owner": owner,
            "capacity": capacity,
            "technique": "inv_latch",
            "not": "ue_unity_inventory_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut i = InvLatch::default();
        let out = i.seal("player", "orb,key,medkit", 24).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["capacity"], 24);
    }
}
