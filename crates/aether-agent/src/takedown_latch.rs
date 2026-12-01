//! TakedownLatch — agent stealth takedown seal (not UE/Unity stealth-kill panels).
//! closes-parity: takedown · extends StealthLatch / MeleeLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct TakedownLatch { pub last_hash: Option<String> }
impl TakedownLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, approach: &str, lethal: &str) -> Result<Value, String> {
        let id = id.trim(); let approach = approach.trim().to_ascii_lowercase(); let lethal = lethal.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(approach.as_str(), "rear" | "ledge" | "cover") { return Err("approach must be rear|ledge|cover".into()); }
        if !matches!(lethal.as_str(), "nonlethal" | "lethal") { return Err("lethal must be nonlethal|lethal".into()); }
        let payload = format!("takedown|{id}|{approach}|{lethal}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"takedown_hash":hash,"id":id,"approach":approach,"lethal":lethal,"technique":"takedown_latch","not":"ue_unity_stealth_kill_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = TakedownLatch::default(); assert_eq!(b.seal("guard_3","rear","nonlethal").unwrap()["approach"], "rear"); } }
