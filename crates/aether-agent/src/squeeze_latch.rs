//! SqueezeLatch — agent squeeze-point seal (not UE/Unity CQB panels).
//! closes-parity: squeeze · extends HallclearLatch / FatalfunnelLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct SqueezeLatch { pub last_hash: Option<String> }
impl SqueezeLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, width: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim(); let width = width.trim().to_ascii_lowercase(); let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(width.as_str(), "tight" | "narrow" | "door") { return Err("width must be tight|narrow|door".into()); }
        if !matches!(pace.as_str(), "slow" | "flow" | "rush") { return Err("pace must be slow|flow|rush".into()); }
        let payload = format!("squeeze|{id}|{width}|{pace}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"squeeze_hash":hash,"id":id,"width":width,"pace":pace,"technique":"squeeze_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = SqueezeLatch::default(); assert_eq!(b.seal("s1","tight","flow").unwrap()["width"], "tight"); } }
