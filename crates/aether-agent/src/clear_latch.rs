//! ClearLatch — agent room-clear seal (not UE/Unity CQB panels).
//! closes-parity: clear · extends BreachLatch / CoverLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct ClearLatch { pub last_hash: Option<String> }
impl ClearLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, pattern: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim(); let pattern = pattern.trim().to_ascii_lowercase(); let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(pattern.as_str(), "pie" | "stack" | "cross") { return Err("pattern must be pie|stack|cross".into()); }
        if !matches!(pace.as_str(), "slow" | "normal" | "fast") { return Err("pace must be slow|normal|fast".into()); }
        let payload = format!("clear|{id}|{pattern}|{pace}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"clear_hash":hash,"id":id,"pattern":pattern,"pace":pace,"technique":"clear_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = ClearLatch::default(); assert_eq!(b.seal("room_b","pie","normal").unwrap()["pattern"], "pie"); } }
