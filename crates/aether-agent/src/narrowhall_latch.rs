//! NarrowhallLatch — agent narrow-hall seal (not UE/Unity CQB panels).
//! closes-parity: narrowhall · extends HallclearLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct NarrowhallLatch { pub last_hash: Option<String> }
impl NarrowhallLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, width: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim(); let width = width.trim().to_ascii_lowercase(); let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(width.as_str(), "tight" | "single" | "double") { return Err("width must be tight|single|double".into()); }
        if !matches!(pace.as_str(), "crawl" | "walk" | "bound") { return Err("pace must be crawl|walk|bound".into()); }
        let payload = format!("narrowhall|{id}|{width}|{pace}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"narrowhall_hash":hash,"id":id,"width":width,"pace":pace,"technique":"narrowhall_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = NarrowhallLatch::default(); assert_eq!(b.seal("h1","tight","crawl").unwrap()["width"], "tight"); } }
