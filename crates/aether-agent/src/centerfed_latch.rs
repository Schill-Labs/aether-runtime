//! CenterfedLatch — agent center-fed room seal (not UE/Unity CQB panels).
//! closes-parity: centerfed · extends RoomdominateLatch / ClearLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct CenterfedLatch { pub last_hash: Option<String> }
impl CenterfedLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, depth: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim(); let depth = depth.trim().to_ascii_lowercase(); let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(depth.as_str(), "shallow" | "mid" | "deep") { return Err("depth must be shallow|mid|deep".into()); }
        if !matches!(pace.as_str(), "slow" | "flow" | "dynamic") { return Err("pace must be slow|flow|dynamic".into()); }
        let payload = format!("centerfed|{id}|{depth}|{pace}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"centerfed_hash":hash,"id":id,"depth":depth,"pace":pace,"technique":"centerfed_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = CenterfedLatch::default(); assert_eq!(b.seal("c1","mid","flow").unwrap()["depth"], "mid"); } }
