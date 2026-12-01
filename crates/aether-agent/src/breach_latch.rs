//! BreachLatch — agent door-breach seal (not UE/Unity breach panels).
//! closes-parity: breach · extends InteractLatch / ThrowLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct BreachLatch { pub last_hash: Option<String> }
impl BreachLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, method: &str, side: &str) -> Result<Value, String> {
        let id = id.trim(); let method = method.trim().to_ascii_lowercase(); let side = side.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(method.as_str(), "kick" | "charge" | "flash") { return Err("method must be kick|charge|flash".into()); }
        if !matches!(side.as_str(), "hinge" | "latch" | "center") { return Err("side must be hinge|latch|center".into()); }
        let payload = format!("breach|{id}|{method}|{side}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"breach_hash":hash,"id":id,"method":method,"side":side,"technique":"breach_latch","not":"ue_unity_breach_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = BreachLatch::default(); assert_eq!(b.seal("door_a","kick","latch").unwrap()["method"], "kick"); } }
