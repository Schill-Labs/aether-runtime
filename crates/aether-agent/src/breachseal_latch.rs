//! BreachsealLatch — agent post-breach seal-off (not UE/Unity breach-seal panels).
//! closes-parity: breachseal · extends BreachLatch / LockdownLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct BreachsealLatch { pub last_hash: Option<String> }
impl BreachsealLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, barrier: &str, hold: &str) -> Result<Value, String> {
        let id = id.trim(); let barrier = barrier.trim().to_ascii_lowercase(); let hold = hold.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(barrier.as_str(), "foam" | "gate" | "net") { return Err("barrier must be foam|gate|net".into()); }
        if !matches!(hold.as_str(), "temp" | "secure" | "permanent") { return Err("hold must be temp|secure|permanent".into()); }
        let payload = format!("breachseal|{id}|{barrier}|{hold}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"breachseal_hash":hash,"id":id,"barrier":barrier,"hold":hold,"technique":"breachseal_latch","not":"ue_unity_breach_seal_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = BreachsealLatch::default(); assert_eq!(b.seal("door1","foam","secure").unwrap()["barrier"], "foam"); } }
