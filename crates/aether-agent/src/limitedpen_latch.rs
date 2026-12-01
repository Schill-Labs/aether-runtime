//! LimitedpenLatch — agent limited-penetration seal (not UE/Unity CQB panels).
//! closes-parity: limitedpen · extends ClearLatch / HallclearLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct LimitedpenLatch { pub last_hash: Option<String> }
impl LimitedpenLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, depth: &str, cover: &str) -> Result<Value, String> {
        let id = id.trim(); let depth = depth.trim().to_ascii_lowercase(); let cover = cover.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(depth.as_str(), "one" | "two" | "three") { return Err("depth must be one|two|three".into()); }
        if !matches!(cover.as_str(), "none" | "hard" | "soft") { return Err("cover must be none|hard|soft".into()); }
        let payload = format!("limitedpen|{id}|{depth}|{cover}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"limitedpen_hash":hash,"id":id,"depth":depth,"cover":cover,"technique":"limitedpen_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = LimitedpenLatch::default(); assert_eq!(b.seal("l1","two","hard").unwrap()["depth"], "two"); } }
