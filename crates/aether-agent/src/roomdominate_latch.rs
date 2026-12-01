//! RoomdominateLatch — agent room-dominate seal (not UE/Unity CQB panels).
//! closes-parity: roomdominate · extends ClearLatch / CrisscrossLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct RoomdominateLatch { pub last_hash: Option<String> }
impl RoomdominateLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, corners: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim(); let corners = corners.trim().to_ascii_lowercase(); let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(corners.as_str(), "near" | "far" | "all") { return Err("corners must be near|far|all".into()); }
        if !matches!(pace.as_str(), "slow" | "flow" | "dynamic") { return Err("pace must be slow|flow|dynamic".into()); }
        let payload = format!("roomdominate|{id}|{corners}|{pace}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"roomdominate_hash":hash,"id":id,"corners":corners,"pace":pace,"technique":"roomdominate_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = RoomdominateLatch::default(); assert_eq!(b.seal("r1","all","flow").unwrap()["corners"], "all"); } }
