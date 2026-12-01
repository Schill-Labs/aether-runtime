//! CloakLatch — agent stealth-cloak seal (not UE/Unity cloak panels).
//! closes-parity: cloak · extends TakedownLatch / DistractLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct CloakLatch { pub last_hash: Option<String> }
impl CloakLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, mode: &str, duration: &str) -> Result<Value, String> {
        let id = id.trim(); let mode = mode.trim().to_ascii_lowercase(); let duration = duration.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(mode.as_str(), "optical" | "thermal" | "full") { return Err("mode must be optical|thermal|full".into()); }
        if !matches!(duration.as_str(), "brief" | "medium" | "long") { return Err("duration must be brief|medium|long".into()); }
        let payload = format!("cloak|{id}|{mode}|{duration}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"cloak_hash":hash,"id":id,"mode":mode,"duration":duration,"technique":"cloak_latch","not":"ue_unity_cloak_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = CloakLatch::default(); assert_eq!(b.seal("c1","optical","brief").unwrap()["mode"], "optical"); } }
