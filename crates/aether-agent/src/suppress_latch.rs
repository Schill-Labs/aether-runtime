//! SuppressLatch — agent area-suppress seal (not UE/Unity suppress panels).
//! closes-parity: suppress · extends CoverFireLatch / OverwatchLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct SuppressLatch { pub last_hash: Option<String> }
impl SuppressLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, volume: &str, duration: &str) -> Result<Value, String> {
        let id = id.trim(); let volume = volume.trim().to_ascii_lowercase(); let duration = duration.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(volume.as_str(), "lane" | "zone" | "point") { return Err("volume must be lane|zone|point".into()); }
        if !matches!(duration.as_str(), "burst" | "sustained" | "long") { return Err("duration must be burst|sustained|long".into()); }
        let payload = format!("suppress|{id}|{volume}|{duration}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"suppress_hash":hash,"id":id,"volume":volume,"duration":duration,"technique":"suppress_latch","not":"ue_unity_suppress_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = SuppressLatch::default(); assert_eq!(b.seal("alley","lane","sustained").unwrap()["volume"], "lane"); } }
