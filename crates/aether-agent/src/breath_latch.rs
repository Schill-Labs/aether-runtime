//! BreathLatch — agent breath-hold seal (not UE Breath / Unity stamina panels).
//! closes-parity: breath hold · extends SwimLatch / StealthLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct BreathLatch { pub last_hash: Option<String> }
impl BreathLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, mode: &str, capacity: &str) -> Result<Value, String> {
        let id = id.trim(); let mode = mode.trim().to_ascii_lowercase(); let capacity = capacity.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(mode.as_str(), "hold" | "release" | "sip") { return Err("mode must be hold|release|sip".into()); }
        if !matches!(capacity.as_str(), "short" | "normal" | "deep") { return Err("capacity must be short|normal|deep".into()); }
        let payload = format!("breath|{id}|{mode}|{capacity}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"breath_hash":hash,"id":id,"mode":mode,"capacity":capacity,"technique":"breath_latch","not":"ue_breath_unity_stamina_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = BreathLatch::default(); assert_eq!(b.seal("yard_dive","hold","deep").unwrap()["mode"], "hold"); } }
