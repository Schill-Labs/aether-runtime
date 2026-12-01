//! CarryLatch — agent carry/pickup seal (not UE Carry / Unity pickup panels).
//! closes-parity: carry · extends InteractLatch / InvLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct CarryLatch { pub last_hash: Option<String> }
impl CarryLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, item_key: &str, grip: &str) -> Result<Value, String> {
        let id = id.trim(); let item_key = item_key.trim(); let grip = grip.trim().to_ascii_lowercase();
        if id.is_empty() || item_key.is_empty() { return Err("id and item_key required".into()); }
        if !matches!(grip.as_str(), "one_hand" | "two_hand" | "shoulder") { return Err("grip must be one_hand|two_hand|shoulder".into()); }
        let payload = format!("carry|{id}|{item_key}|{grip}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"carry_hash":hash,"id":id,"item_key":item_key,"grip":grip,"technique":"carry_latch","not":"ue_carry_unity_pickup_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut c = CarryLatch::default(); assert_eq!(c.seal("yard_box","prop.crate","two_hand").unwrap()["grip"], "two_hand"); } }
