//! StunLatch — agent stun/disable seal (not UE/Unity stun panels).
//! closes-parity: stun · extends FlashbangLatch / TakedownLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct StunLatch { pub last_hash: Option<String> }
impl StunLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, method: &str, duration: &str) -> Result<Value, String> {
        let id = id.trim(); let method = method.trim().to_ascii_lowercase(); let duration = duration.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(method.as_str(), "baton" | "taser" | "gas") { return Err("method must be baton|taser|gas".into()); }
        if !matches!(duration.as_str(), "brief" | "medium" | "long") { return Err("duration must be brief|medium|long".into()); }
        let payload = format!("stun|{id}|{method}|{duration}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"stun_hash":hash,"id":id,"method":method,"duration":duration,"technique":"stun_latch","not":"ue_unity_stun_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = StunLatch::default(); assert_eq!(b.seal("s1","taser","brief").unwrap()["method"], "taser"); } }
