//! BlindLatch — agent blindfire seal (not UE BlindFire / Unity hipfire panels).
//! closes-parity: blindfire · extends AimLatch / CoverLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct BlindLatch { pub last_hash: Option<String> }
impl BlindLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, side: &str, accuracy: &str) -> Result<Value, String> {
        let id = id.trim(); let side = side.trim().to_ascii_lowercase(); let accuracy = accuracy.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(side.as_str(), "left" | "right" | "over") { return Err("side must be left|right|over".into()); }
        if !matches!(accuracy.as_str(), "wild" | "spread" | "trained") { return Err("accuracy must be wild|spread|trained".into()); }
        let payload = format!("blind|{id}|{side}|{accuracy}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"blind_hash":hash,"id":id,"side":side,"accuracy":accuracy,"technique":"blind_latch","not":"ue_blindfire_unity_hipfire_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = BlindLatch::default(); assert_eq!(b.seal("yard_blind","over","spread").unwrap()["side"], "over"); } }
