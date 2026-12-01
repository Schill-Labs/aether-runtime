//! HallclearLatch — agent hallway-clear seal (not UE/Unity CQB panels).
//! closes-parity: hallclear · extends ClearLatch / SliceLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct HallclearLatch { pub last_hash: Option<String> }
impl HallclearLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, width: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim(); let width = width.trim().to_ascii_lowercase(); let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(width.as_str(), "narrow" | "wide" | "t") { return Err("width must be narrow|wide|t".into()); }
        if !matches!(pace.as_str(), "slow" | "flow" | "dynamic") { return Err("pace must be slow|flow|dynamic".into()); }
        let payload = format!("hallclear|{id}|{width}|{pace}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"hallclear_hash":hash,"id":id,"width":width,"pace":pace,"technique":"hallclear_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = HallclearLatch::default(); assert_eq!(b.seal("h1","narrow","flow").unwrap()["width"], "narrow"); } }
