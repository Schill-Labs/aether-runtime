//! ExtractLatch — agent exfil seal (not UE/Unity extraction panels).
//! closes-parity: extract · extends TravelLatch / ZoneLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct ExtractLatch { pub last_hash: Option<String> }
impl ExtractLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, mode: &str, risk: &str) -> Result<Value, String> {
        let id = id.trim(); let mode = mode.trim().to_ascii_lowercase(); let risk = risk.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(mode.as_str(), "heli" | "boat" | "walk") { return Err("mode must be heli|boat|walk".into()); }
        if !matches!(risk.as_str(), "hot" | "warm" | "cold") { return Err("risk must be hot|warm|cold".into()); }
        let payload = format!("extract|{id}|{mode}|{risk}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"extract_hash":hash,"id":id,"mode":mode,"risk":risk,"technique":"extract_latch","not":"ue_unity_extraction_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = ExtractLatch::default(); assert_eq!(b.seal("lz_1","heli","hot").unwrap()["mode"], "heli"); } }
