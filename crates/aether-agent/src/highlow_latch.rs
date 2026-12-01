//! HighlowLatch — agent high-low entry seal (not UE/Unity CQB panels).
//! closes-parity: highlow · extends StackupLatch / ButtonhookLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct HighlowLatch { pub last_hash: Option<String> }
impl HighlowLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, high: &str, low: &str) -> Result<Value, String> {
        let id = id.trim(); let high = high.trim().to_ascii_lowercase(); let low = low.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(high.as_str(), "left" | "right") { return Err("high must be left|right".into()); }
        if !matches!(low.as_str(), "left" | "right") { return Err("low must be left|right".into()); }
        let payload = format!("highlow|{id}|{high}|{low}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"highlow_hash":hash,"id":id,"high":high,"low":low,"technique":"highlow_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = HighlowLatch::default(); assert_eq!(b.seal("h1","left","right").unwrap()["high"], "left"); } }
