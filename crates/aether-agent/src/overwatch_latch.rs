//! OverwatchLatch — agent overwatch hold seal (not UE/Unity overwatch panels).
//! closes-parity: overwatch · extends AimLatch / CoverLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct OverwatchLatch { pub last_hash: Option<String> }
impl OverwatchLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, arc: &str, trigger: &str) -> Result<Value, String> {
        let id = id.trim(); let arc = arc.trim().to_ascii_lowercase(); let trigger = trigger.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(arc.as_str(), "narrow" | "wide" | "door") { return Err("arc must be narrow|wide|door".into()); }
        if !matches!(trigger.as_str(), "sight" | "sound" | "timer") { return Err("trigger must be sight|sound|timer".into()); }
        let payload = format!("overwatch|{id}|{arc}|{trigger}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"overwatch_hash":hash,"id":id,"arc":arc,"trigger":trigger,"technique":"overwatch_latch","not":"ue_unity_overwatch_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = OverwatchLatch::default(); assert_eq!(b.seal("hall_ow","door","sight").unwrap()["arc"], "door"); } }
