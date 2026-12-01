//! PieLatch — agent pieing seal (not UE/Unity CQB panels).
//! closes-parity: pie · extends SliceLatch / MirrorLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct PieLatch { pub last_hash: Option<String> }
impl PieLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, arc: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim(); let arc = arc.trim().to_ascii_lowercase(); let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(arc.as_str(), "narrow" | "wide" | "full") { return Err("arc must be narrow|wide|full".into()); }
        if !matches!(pace.as_str(), "slow" | "flow" | "dynamic") { return Err("pace must be slow|flow|dynamic".into()); }
        let payload = format!("pie|{id}|{arc}|{pace}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"pie_hash":hash,"id":id,"arc":arc,"pace":pace,"technique":"pie_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = PieLatch::default(); assert_eq!(b.seal("p1","narrow","slow").unwrap()["arc"], "narrow"); } }
