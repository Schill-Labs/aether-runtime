//! RooftopLatch — agent rooftop seal (not UE/Unity CQB panels).
//! closes-parity: rooftop · extends BoundingLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct RooftopLatch { pub last_hash: Option<String> }
impl RooftopLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, edge: &str, overwatch: &str) -> Result<Value, String> {
        let id = id.trim(); let edge = edge.trim().to_ascii_lowercase(); let overwatch = overwatch.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(edge.as_str(), "parapet" | "open" | "skylight") { return Err("edge must be parapet|open|skylight".into()); }
        if !matches!(overwatch.as_str(), "hold" | "scan" | "bound") { return Err("overwatch must be hold|scan|bound".into()); }
        let payload = format!("rooftop|{id}|{edge}|{overwatch}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"rooftop_hash":hash,"id":id,"edge":edge,"overwatch":overwatch,"technique":"rooftop_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = RooftopLatch::default(); assert_eq!(b.seal("r1","parapet","hold").unwrap()["edge"], "parapet"); } }
