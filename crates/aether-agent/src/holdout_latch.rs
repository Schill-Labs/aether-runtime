//! HoldoutLatch — agent defend-wave seal (not UE/Unity holdout panels).
//! closes-parity: holdout · extends WaveLatch / CoverLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct HoldoutLatch { pub last_hash: Option<String> }
impl HoldoutLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, waves: &str, posture: &str) -> Result<Value, String> {
        let id = id.trim(); let waves = waves.trim().to_ascii_lowercase(); let posture = posture.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(waves.as_str(), "3" | "5" | "endless") { return Err("waves must be 3|5|endless".into()); }
        if !matches!(posture.as_str(), "fortify" | "mobile" | "bait") { return Err("posture must be fortify|mobile|bait".into()); }
        let payload = format!("holdout|{id}|{waves}|{posture}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"holdout_hash":hash,"id":id,"waves":waves,"posture":posture,"technique":"holdout_latch","not":"ue_unity_holdout_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = HoldoutLatch::default(); assert_eq!(b.seal("roof_a","5","fortify").unwrap()["waves"], "5"); } }
