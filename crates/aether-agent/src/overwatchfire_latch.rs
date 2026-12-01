//! OverwatchfireLatch — agent overwatch-fire seal (not UE/Unity overwatch-fire panels).
//! closes-parity: overwatchfire · extends OverwatchLatch / CoverfireLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct OverwatchfireLatch { pub last_hash: Option<String> }
impl OverwatchfireLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, arc: &str, discipline: &str) -> Result<Value, String> {
        let id = id.trim(); let arc = arc.trim().to_ascii_lowercase(); let discipline = discipline.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(arc.as_str(), "narrow" | "sector" | "full") { return Err("arc must be narrow|sector|full".into()); }
        if !matches!(discipline.as_str(), "hold" | "engage" | "free") { return Err("discipline must be hold|engage|free".into()); }
        let payload = format!("overwatchfire|{id}|{arc}|{discipline}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"overwatchfire_hash":hash,"id":id,"arc":arc,"discipline":discipline,"technique":"overwatchfire_latch","not":"ue_unity_overwatch_fire_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = OverwatchfireLatch::default(); assert_eq!(b.seal("ow1","sector","hold").unwrap()["arc"], "sector"); } }
