//! MarkLatch — agent target-mark seal (not UE/Unity mark panels).
//! closes-parity: mark · extends SpotLatch / ReconLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct MarkLatch { pub last_hash: Option<String> }
impl MarkLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, kind: &str, priority: &str) -> Result<Value, String> {
        let id = id.trim(); let kind = kind.trim().to_ascii_lowercase(); let priority = priority.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(kind.as_str(), "laser" | "paint" | "ping") { return Err("kind must be laser|paint|ping".into()); }
        if !matches!(priority.as_str(), "low" | "normal" | "high") { return Err("priority must be low|normal|high".into()); }
        let payload = format!("mark|{id}|{kind}|{priority}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"mark_hash":hash,"id":id,"kind":kind,"priority":priority,"technique":"mark_latch","not":"ue_unity_mark_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = MarkLatch::default(); assert_eq!(b.seal("t1","laser","high").unwrap()["kind"], "laser"); } }
