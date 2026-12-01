//! CourtyardLatch — agent courtyard seal (not UE/Unity CQB panels).
//! closes-parity: courtyard · extends BoundingLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct CourtyardLatch { pub last_hash: Option<String> }
impl CourtyardLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, shape: &str, overwatch: &str) -> Result<Value, String> {
        let id = id.trim(); let shape = shape.trim().to_ascii_lowercase(); let overwatch = overwatch.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(shape.as_str(), "square" | "l" | "u") { return Err("shape must be square|l|u".into()); }
        if !matches!(overwatch.as_str(), "roof" | "window" | "none") { return Err("overwatch must be roof|window|none".into()); }
        let payload = format!("courtyard|{id}|{shape}|{overwatch}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"courtyard_hash":hash,"id":id,"shape":shape,"overwatch":overwatch,"technique":"courtyard_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = CourtyardLatch::default(); assert_eq!(b.seal("c1","l","roof").unwrap()["shape"], "l"); } }
