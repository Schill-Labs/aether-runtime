//! RagdollLatch — agent ragdoll seal (not UE Ragdoll / Unity physics puppet panels).
//! closes-parity: ragdoll · extends JointLatch / MeleeLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct RagdollLatch { pub last_hash: Option<String> }
impl RagdollLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, mode: &str, blend: &str) -> Result<Value, String> {
        let id = id.trim(); let mode = mode.trim().to_ascii_lowercase(); let blend = blend.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(mode.as_str(), "full" | "partial" | "getup") { return Err("mode must be full|partial|getup".into()); }
        if !matches!(blend.as_str(), "snap" | "smooth" | "driven") { return Err("blend must be snap|smooth|driven".into()); }
        let payload = format!("ragdoll|{id}|{mode}|{blend}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"ragdoll_hash":hash,"id":id,"mode":mode,"blend":blend,"technique":"ragdoll_latch","not":"ue_ragdoll_unity_puppet_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut r = RagdollLatch::default(); assert_eq!(r.seal("yard_rag","full","smooth").unwrap()["mode"], "full"); } }
