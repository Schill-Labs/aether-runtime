//! PeekLatch — agent lean/peek seal (not UE/Unity peek panels).
//! closes-parity: peek · extends SliceLatch / CoverLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct PeekLatch { pub last_hash: Option<String> }
impl PeekLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, side: &str, depth: &str) -> Result<Value, String> {
        let id = id.trim(); let side = side.trim().to_ascii_lowercase(); let depth = depth.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(side.as_str(), "left" | "right" | "up") { return Err("side must be left|right|up".into()); }
        if !matches!(depth.as_str(), "shallow" | "deep" | "blind") { return Err("depth must be shallow|deep|blind".into()); }
        let payload = format!("peek|{id}|{side}|{depth}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"peek_hash":hash,"id":id,"side":side,"depth":depth,"technique":"peek_latch","not":"ue_unity_peek_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = PeekLatch::default(); assert_eq!(b.seal("p1","left","shallow").unwrap()["side"], "left"); } }
