//! AlleyLatch — agent alley seal (not UE/Unity CQB panels).
//! closes-parity: alley · extends NarrowhallLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct AlleyLatch { pub last_hash: Option<String> }
impl AlleyLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, length: &str, cover: &str) -> Result<Value, String> {
        let id = id.trim(); let length = length.trim().to_ascii_lowercase(); let cover = cover.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(length.as_str(), "short" | "mid" | "long") { return Err("length must be short|mid|long".into()); }
        if !matches!(cover.as_str(), "dumpster" | "door" | "open") { return Err("cover must be dumpster|door|open".into()); }
        let payload = format!("alley|{id}|{length}|{cover}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"alley_hash":hash,"id":id,"length":length,"cover":cover,"technique":"alley_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = AlleyLatch::default(); assert_eq!(b.seal("a1","mid","dumpster").unwrap()["cover"], "dumpster"); } }
