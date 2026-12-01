//! BreachholdLatch — agent breach-and-hold seal (not UE/Unity breach-hold panels).
//! closes-parity: breachhold · extends BreachLatch / HoldoutLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct BreachholdLatch { pub last_hash: Option<String> }
impl BreachholdLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, entry: &str, posture: &str) -> Result<Value, String> {
        let id = id.trim(); let entry = entry.trim().to_ascii_lowercase(); let posture = posture.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(entry.as_str(), "door" | "window" | "wall") { return Err("entry must be door|window|wall".into()); }
        if !matches!(posture.as_str(), "stack" | "spread" | "anchor") { return Err("posture must be stack|spread|anchor".into()); }
        let payload = format!("breachhold|{id}|{entry}|{posture}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"breachhold_hash":hash,"id":id,"entry":entry,"posture":posture,"technique":"breachhold_latch","not":"ue_unity_breach_hold_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = BreachholdLatch::default(); assert_eq!(b.seal("room1","door","stack").unwrap()["entry"], "door"); } }
