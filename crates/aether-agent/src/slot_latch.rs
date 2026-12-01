//! SlotLatch — agent equipment slot seal (not UE Equipment / Unity inventory equip panels).
//!
//! closes-parity: equipment slots · extends InvLatch / PerkLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct SlotLatch {
    pub last_hash: Option<String>,
}

impl SlotLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal an equip: owner + slot + item → hash.
    pub fn seal(&mut self, owner: &str, slot: &str, item: &str) -> Result<Value, String> {
        let owner = owner.trim();
        let slot = slot.trim().to_ascii_lowercase();
        let item = item.trim();
        if owner.is_empty() || item.is_empty() {
            return Err("owner and item required".into());
        }
        if !matches!(
            slot.as_str(),
            "head" | "chest" | "hands" | "legs" | "feet" | "weapon" | "offhand" | "trinket"
        ) {
            return Err("slot must be head|chest|hands|legs|feet|weapon|offhand|trinket".into());
        }
        let payload = format!("slot|{owner}|{slot}|{item}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "slot_hash": hash,
            "owner": owner,
            "slot": slot,
            "item": item,
            "technique": "slot_latch",
            "not": "ue_equipment_unity_equip_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut s = SlotLatch::default();
        let out = s.seal("player", "weapon", "neon_blade").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["slot"], "weapon");
    }
}
