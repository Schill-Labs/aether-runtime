//! SliceLatch — agent pie-slice peek seal (not UE/Unity slice panels).
//! closes-parity: slice · extends ClearLatch / SpotLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct SliceLatch { pub last_hash: Option<String> }
impl SliceLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, angle: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim(); let angle = angle.trim().to_ascii_lowercase(); let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(angle.as_str(), "narrow" | "wide" | "full") { return Err("angle must be narrow|wide|full".into()); }
        if !matches!(pace.as_str(), "slow" | "normal" | "fast") { return Err("pace must be slow|normal|fast".into()); }
        let payload = format!("slice|{id}|{angle}|{pace}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"slice_hash":hash,"id":id,"angle":angle,"pace":pace,"technique":"slice_latch","not":"ue_unity_slice_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = SliceLatch::default(); assert_eq!(b.seal("corner","narrow","slow").unwrap()["angle"], "narrow"); } }
