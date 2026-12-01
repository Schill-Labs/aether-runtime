//! CrossdeckLatch — agent cross-deck seal (not UE/Unity CQB panels).
//! closes-parity: crossdeck · extends HallclearLatch / BoundingLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct CrossdeckLatch { pub last_hash: Option<String> }
impl CrossdeckLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, span: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim(); let span = span.trim().to_ascii_lowercase(); let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(span.as_str(), "short" | "mid" | "long") { return Err("span must be short|mid|long".into()); }
        if !matches!(pace.as_str(), "slow" | "flow" | "rush") { return Err("pace must be slow|flow|rush".into()); }
        let payload = format!("crossdeck|{id}|{span}|{pace}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"crossdeck_hash":hash,"id":id,"span":span,"pace":pace,"technique":"crossdeck_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = CrossdeckLatch::default(); assert_eq!(b.seal("x1","mid","flow").unwrap()["span"], "mid"); } }
