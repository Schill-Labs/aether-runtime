//! CrisscrossLatch — agent crisscross entry seal (not UE/Unity CQB panels).
//! closes-parity: crisscross · extends StackupLatch / ClearLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct CrisscrossLatch { pub last_hash: Option<String> }
impl CrisscrossLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, lead: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim(); let lead = lead.trim().to_ascii_lowercase(); let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(lead.as_str(), "left" | "right" | "point") { return Err("lead must be left|right|point".into()); }
        if !matches!(pace.as_str(), "slow" | "flow" | "dynamic") { return Err("pace must be slow|flow|dynamic".into()); }
        let payload = format!("crisscross|{id}|{lead}|{pace}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"crisscross_hash":hash,"id":id,"lead":lead,"pace":pace,"technique":"crisscross_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = CrisscrossLatch::default(); assert_eq!(b.seal("c1","point","flow").unwrap()["lead"], "point"); } }
