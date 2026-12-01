//! StrafeLatch — agent strafe seal (not UE Strafe / Unity move panels).
//! closes-parity: strafe · extends SprintLatch / AimLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct StrafeLatch { pub last_hash: Option<String> }
impl StrafeLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, side: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim(); let side = side.trim().to_ascii_lowercase(); let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(side.as_str(), "left" | "right" | "both") { return Err("side must be left|right|both".into()); }
        if !matches!(pace.as_str(), "walk" | "run" | "sprint") { return Err("pace must be walk|run|sprint".into()); }
        let payload = format!("strafe|{id}|{side}|{pace}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"strafe_hash":hash,"id":id,"side":side,"pace":pace,"technique":"strafe_latch","not":"ue_strafe_unity_move_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut s = StrafeLatch::default(); assert_eq!(s.seal("yard_strafe","left","run").unwrap()["side"], "left"); } }
