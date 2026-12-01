//! QuickpeekLatch — agent quick-peek seal (not UE/Unity CQB panels).
//! closes-parity: quickpeek · extends SliceLatch / PeekLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct QuickpeekLatch { pub last_hash: Option<String> }
impl QuickpeekLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, side: &str, duration: &str) -> Result<Value, String> {
        let id = id.trim(); let side = side.trim().to_ascii_lowercase(); let duration = duration.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(side.as_str(), "left" | "right" | "up") { return Err("side must be left|right|up".into()); }
        if !matches!(duration.as_str(), "flash" | "short" | "hold") { return Err("duration must be flash|short|hold".into()); }
        let payload = format!("quickpeek|{id}|{side}|{duration}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"quickpeek_hash":hash,"id":id,"side":side,"duration":duration,"technique":"quickpeek_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = QuickpeekLatch::default(); assert_eq!(b.seal("q1","left","flash").unwrap()["duration"], "flash"); } }
