//! StanceLatch — agent combat stance seal (not UE Stance / Unity pose panels).
//! closes-parity: stance · extends CrouchLatch / AimLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct StanceLatch { pub last_hash: Option<String> }
impl StanceLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, pose: &str, ready: &str) -> Result<Value, String> {
        let id = id.trim(); let pose = pose.trim().to_ascii_lowercase(); let ready = ready.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(pose.as_str(), "neutral" | "aggressive" | "defensive") { return Err("pose must be neutral|aggressive|defensive".into()); }
        if !matches!(ready.as_str(), "loose" | "guard" | "set") { return Err("ready must be loose|guard|set".into()); }
        let payload = format!("stance|{id}|{pose}|{ready}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"stance_hash":hash,"id":id,"pose":pose,"ready":ready,"technique":"stance_latch","not":"ue_stance_unity_pose_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut s = StanceLatch::default(); assert_eq!(s.seal("yard_stance","aggressive","guard").unwrap()["pose"], "aggressive"); } }
