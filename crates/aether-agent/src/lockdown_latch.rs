//! LockdownLatch — agent area lockdown seal (not UE/Unity lockdown panels).
//! closes-parity: lockdown · extends GateLatch / ZoneLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct LockdownLatch { pub last_hash: Option<String> }
impl LockdownLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, scope: &str, level: &str) -> Result<Value, String> {
        let id = id.trim(); let scope = scope.trim().to_ascii_lowercase(); let level = level.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(scope.as_str(), "room" | "floor" | "wing") { return Err("scope must be room|floor|wing".into()); }
        if !matches!(level.as_str(), "soft" | "hard" | "total") { return Err("level must be soft|hard|total".into()); }
        let payload = format!("lockdown|{id}|{scope}|{level}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"lockdown_hash":hash,"id":id,"scope":scope,"level":level,"technique":"lockdown_latch","not":"ue_unity_lockdown_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = LockdownLatch::default(); assert_eq!(b.seal("wing_c","floor","hard").unwrap()["scope"], "floor"); } }
