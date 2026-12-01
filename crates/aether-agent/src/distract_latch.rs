//! DistractLatch — agent distraction seal (not UE Distract / Unity AI bait panels).
//! closes-parity: distract · extends StealthLatch / ThrowLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct DistractLatch { pub last_hash: Option<String> }
impl DistractLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, bait: &str, radius: &str) -> Result<Value, String> {
        let id = id.trim(); let bait = bait.trim().to_ascii_lowercase(); let radius = radius.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(bait.as_str(), "noise" | "light" | "object") { return Err("bait must be noise|light|object".into()); }
        if !matches!(radius.as_str(), "small" | "medium" | "large") { return Err("radius must be small|medium|large".into()); }
        let payload = format!("distract|{id}|{bait}|{radius}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"distract_hash":hash,"id":id,"bait":bait,"radius":radius,"technique":"distract_latch","not":"ue_distract_unity_ai_bait_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut d = DistractLatch::default(); assert_eq!(d.seal("yard_bait","noise","medium").unwrap()["bait"], "noise"); } }
