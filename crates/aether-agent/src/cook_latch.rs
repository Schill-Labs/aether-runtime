//! CookLatch — agent grenade-cook seal (not UE/Unity grenade panels).
//! closes-parity: cook · extends ThrowLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct CookLatch { pub last_hash: Option<String> }
impl CookLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, fuse: &str, release: &str) -> Result<Value, String> {
        let id = id.trim(); let fuse = fuse.trim().to_ascii_lowercase(); let release = release.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(fuse.as_str(), "short" | "mid" | "long") { return Err("fuse must be short|mid|long".into()); }
        if !matches!(release.as_str(), "lob" | "roll" | "drop") { return Err("release must be lob|roll|drop".into()); }
        let payload = format!("cook|{id}|{fuse}|{release}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"cook_hash":hash,"id":id,"fuse":fuse,"release":release,"technique":"cook_latch","not":"ue_unity_grenade_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = CookLatch::default(); assert_eq!(b.seal("frag_1","short","lob").unwrap()["fuse"], "short"); } }
