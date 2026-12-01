//! FlashbangLatch — agent flashbang seal (not UE/Unity stun panels).
//! closes-parity: flashbang · extends CookLatch / ClearLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct FlashbangLatch { pub last_hash: Option<String> }
impl FlashbangLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, power: &str, fuse: &str) -> Result<Value, String> {
        let id = id.trim(); let power = power.trim().to_ascii_lowercase(); let fuse = fuse.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(power.as_str(), "low" | "standard" | "high") { return Err("power must be low|standard|high".into()); }
        if !matches!(fuse.as_str(), "short" | "medium" | "long") { return Err("fuse must be short|medium|long".into()); }
        let payload = format!("flashbang|{id}|{power}|{fuse}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"flashbang_hash":hash,"id":id,"power":power,"fuse":fuse,"technique":"flashbang_latch","not":"ue_unity_stun_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = FlashbangLatch::default(); assert_eq!(b.seal("fb1","standard","short").unwrap()["power"], "standard"); } }
