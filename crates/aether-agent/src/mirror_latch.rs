//! MirrorLatch — agent mirror-corner seal (not UE/Unity mirror panels).
//! closes-parity: mirror · extends SliceLatch / HallclearLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct MirrorLatch { pub last_hash: Option<String> }
impl MirrorLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, hand: &str, angle: &str) -> Result<Value, String> {
        let id = id.trim(); let hand = hand.trim().to_ascii_lowercase(); let angle = angle.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(hand.as_str(), "left" | "right") { return Err("hand must be left|right".into()); }
        if !matches!(angle.as_str(), "tight" | "wide" | "check") { return Err("angle must be tight|wide|check".into()); }
        let payload = format!("mirror|{id}|{hand}|{angle}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"mirror_hash":hash,"id":id,"hand":hand,"angle":angle,"technique":"mirror_latch","not":"ue_unity_mirror_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = MirrorLatch::default(); assert_eq!(b.seal("m1","left","tight").unwrap()["hand"], "left"); } }
