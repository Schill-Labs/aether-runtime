//! CornerclearLatch — agent corner-clear seal (not UE/Unity CQB panels).
//! closes-parity: cornerclear · extends PieLatch / SliceLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct CornerclearLatch { pub last_hash: Option<String> }
impl CornerclearLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, hand: &str, depth: &str) -> Result<Value, String> {
        let id = id.trim(); let hand = hand.trim().to_ascii_lowercase(); let depth = depth.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(hand.as_str(), "left" | "right") { return Err("hand must be left|right".into()); }
        if !matches!(depth.as_str(), "shallow" | "deep" | "blind") { return Err("depth must be shallow|deep|blind".into()); }
        let payload = format!("cornerclear|{id}|{hand}|{depth}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"cornerclear_hash":hash,"id":id,"hand":hand,"depth":depth,"technique":"cornerclear_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = CornerclearLatch::default(); assert_eq!(b.seal("c1","left","shallow").unwrap()["hand"], "left"); } }
