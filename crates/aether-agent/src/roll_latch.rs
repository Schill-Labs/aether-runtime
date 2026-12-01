//! RollLatch — agent combat roll seal (not UE Roll / Unity roll panels).
//! closes-parity: combat roll · extends DashLatch / SlideLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct RollLatch { pub last_hash: Option<String> }
impl RollLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, direction: &str, recover: &str) -> Result<Value, String> {
        let id = id.trim(); let direction = direction.trim().to_ascii_lowercase(); let recover = recover.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(direction.as_str(), "forward" | "back" | "left" | "right") { return Err("direction must be forward|back|left|right".into()); }
        if !matches!(recover.as_str(), "fast" | "normal" | "heavy") { return Err("recover must be fast|normal|heavy".into()); }
        let payload = format!("roll|{id}|{direction}|{recover}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"roll_hash":hash,"id":id,"direction":direction,"recover":recover,"technique":"roll_latch","not":"ue_roll_unity_roll_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut r = RollLatch::default(); assert_eq!(r.seal("yard_roll","forward","fast").unwrap()["direction"], "forward"); } }
