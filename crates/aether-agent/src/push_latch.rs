//! PushLatch — agent push/pull seal (not UE Push / Unity physics interact panels).
//! closes-parity: push/pull · extends CarryLatch / InteractLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct PushLatch { pub last_hash: Option<String> }
impl PushLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, target_key: &str, force: &str) -> Result<Value, String> {
        let id = id.trim(); let target_key = target_key.trim(); let force = force.trim().to_ascii_lowercase();
        if id.is_empty() || target_key.is_empty() { return Err("id and target_key required".into()); }
        if !matches!(force.as_str(), "nudge" | "shove" | "heave") { return Err("force must be nudge|shove|heave".into()); }
        let payload = format!("push|{id}|{target_key}|{force}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"push_hash":hash,"id":id,"target_key":target_key,"force":force,"technique":"push_latch","not":"ue_push_unity_physics_interact_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut p = PushLatch::default(); assert_eq!(p.seal("yard_push","prop.crate","shove").unwrap()["force"], "shove"); } }
