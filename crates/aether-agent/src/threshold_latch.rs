//! ThresholdLatch — agent door-threshold seal (not UE/Unity threshold panels).
//! closes-parity: threshold · extends StackupLatch / BreachLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct ThresholdLatch { pub last_hash: Option<String> }
impl ThresholdLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, cross: &str, cover: &str) -> Result<Value, String> {
        let id = id.trim(); let cross = cross.trim().to_ascii_lowercase(); let cover = cover.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(cross.as_str(), "step" | "rush" | "hold") { return Err("cross must be step|rush|hold".into()); }
        if !matches!(cover.as_str(), "none" | "hard" | "soft") { return Err("cover must be none|hard|soft".into()); }
        let payload = format!("threshold|{id}|{cross}|{cover}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"threshold_hash":hash,"id":id,"cross":cross,"cover":cover,"technique":"threshold_latch","not":"ue_unity_threshold_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = ThresholdLatch::default(); assert_eq!(b.seal("t1","step","hard").unwrap()["cross"], "step"); } }
