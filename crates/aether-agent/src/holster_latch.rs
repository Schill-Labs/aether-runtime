//! HolsterLatch — agent holster/draw seal (not UE Holster / Unity equip panels).
//! closes-parity: holster · extends SlotLatch / AimLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct HolsterLatch { pub last_hash: Option<String> }
impl HolsterLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, weapon_key: &str, action: &str) -> Result<Value, String> {
        let id = id.trim(); let weapon_key = weapon_key.trim(); let action = action.trim().to_ascii_lowercase();
        if id.is_empty() || weapon_key.is_empty() { return Err("id and weapon_key required".into()); }
        if !matches!(action.as_str(), "draw" | "holster" | "swap") { return Err("action must be draw|holster|swap".into()); }
        let payload = format!("holster|{id}|{weapon_key}|{action}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"holster_hash":hash,"id":id,"weapon_key":weapon_key,"action":action,"technique":"holster_latch","not":"ue_holster_unity_equip_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut h = HolsterLatch::default(); assert_eq!(h.seal("yard_holster","w.rifle","draw").unwrap()["action"], "draw"); } }
