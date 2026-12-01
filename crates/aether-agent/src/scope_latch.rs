//! ScopeLatch — agent optic/scope seal (not UE Scope / Unity optic panels).
//! closes-parity: optics · extends AimLatch / FlashLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct ScopeLatch { pub last_hash: Option<String> }
impl ScopeLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, zoom: &str, reticle: &str) -> Result<Value, String> {
        let id = id.trim(); let zoom = zoom.trim().to_ascii_lowercase(); let reticle = reticle.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(zoom.as_str(), "1x" | "2x" | "4x" | "8x") { return Err("zoom must be 1x|2x|4x|8x".into()); }
        if !matches!(reticle.as_str(), "dot" | "cross" | "holo") { return Err("reticle must be dot|cross|holo".into()); }
        let payload = format!("scope|{id}|{zoom}|{reticle}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"scope_hash":hash,"id":id,"zoom":zoom,"reticle":reticle,"technique":"scope_latch","not":"ue_scope_unity_optic_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut s = ScopeLatch::default(); assert_eq!(s.seal("yard_scope","4x","dot").unwrap()["zoom"], "4x"); } }
