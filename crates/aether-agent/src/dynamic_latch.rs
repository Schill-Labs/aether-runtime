//! DynamicLatch — agent dynamic-entry seal (not UE/Unity CQB panels).
//! closes-parity: dynamic · extends ClearLatch / ButtonhookLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct DynamicLatch { pub last_hash: Option<String> }
impl DynamicLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, speed: &str, cover: &str) -> Result<Value, String> {
        let id = id.trim(); let speed = speed.trim().to_ascii_lowercase(); let cover = cover.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(speed.as_str(), "rush" | "burst" | "flood") { return Err("speed must be rush|burst|flood".into()); }
        if !matches!(cover.as_str(), "none" | "hard" | "soft") { return Err("cover must be none|hard|soft".into()); }
        let payload = format!("dynamic|{id}|{speed}|{cover}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"dynamic_hash":hash,"id":id,"speed":speed,"cover":cover,"technique":"dynamic_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = DynamicLatch::default(); assert_eq!(b.seal("d1","rush","soft").unwrap()["speed"], "rush"); } }
