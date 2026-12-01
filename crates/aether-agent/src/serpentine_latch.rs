//! SerpentineLatch — agent serpentine path seal (not UE/Unity CQB panels).
//! closes-parity: serpentine · extends HallclearLatch / BoundingLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct SerpentineLatch { pub last_hash: Option<String> }
impl SerpentineLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, turns: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim(); let turns = turns.trim().to_ascii_lowercase(); let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(turns.as_str(), "one" | "two" | "multi") { return Err("turns must be one|two|multi".into()); }
        if !matches!(pace.as_str(), "slow" | "flow" | "rush") { return Err("pace must be slow|flow|rush".into()); }
        let payload = format!("serpentine|{id}|{turns}|{pace}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"serpentine_hash":hash,"id":id,"turns":turns,"pace":pace,"technique":"serpentine_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = SerpentineLatch::default(); assert_eq!(b.seal("s1","two","flow").unwrap()["turns"], "two"); } }
