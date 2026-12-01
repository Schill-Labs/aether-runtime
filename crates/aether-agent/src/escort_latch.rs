//! EscortLatch — agent escort/protect seal (not UE/Unity escort panels).
//! closes-parity: escort · extends AiLatch / PartyLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct EscortLatch { pub last_hash: Option<String> }
impl EscortLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, stance: &str, range: &str) -> Result<Value, String> {
        let id = id.trim(); let stance = stance.trim().to_ascii_lowercase(); let range = range.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(stance.as_str(), "close" | "loose" | "rear") { return Err("stance must be close|loose|rear".into()); }
        if !matches!(range.as_str(), "near" | "mid" | "far") { return Err("range must be near|mid|far".into()); }
        let payload = format!("escort|{id}|{stance}|{range}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"escort_hash":hash,"id":id,"stance":stance,"range":range,"technique":"escort_latch","not":"ue_unity_escort_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = EscortLatch::default(); assert_eq!(b.seal("vip_1","close","near").unwrap()["stance"], "close"); } }
