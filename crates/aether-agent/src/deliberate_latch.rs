//! DeliberateLatch — agent deliberate-clear seal (not UE/Unity CQB panels).
//! closes-parity: deliberate · extends ClearLatch / LimitedpenLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct DeliberateLatch { pub last_hash: Option<String> }
impl DeliberateLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, sector: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim(); let sector = sector.trim().to_ascii_lowercase(); let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(sector.as_str(), "near" | "mid" | "far") { return Err("sector must be near|mid|far".into()); }
        if !matches!(pace.as_str(), "crawl" | "walk" | "bound") { return Err("pace must be crawl|walk|bound".into()); }
        let payload = format!("deliberate|{id}|{sector}|{pace}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"deliberate_hash":hash,"id":id,"sector":sector,"pace":pace,"technique":"deliberate_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = DeliberateLatch::default(); assert_eq!(b.seal("d1","near","walk").unwrap()["sector"], "near"); } }
