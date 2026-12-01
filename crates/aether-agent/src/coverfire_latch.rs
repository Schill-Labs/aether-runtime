//! CoverfireLatch — agent covering-fire seal (not UE/Unity cover-fire panels).
//! closes-parity: coverfire · extends SuppressLatch / OverwatchLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct CoverfireLatch { pub last_hash: Option<String> }
impl CoverfireLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, pattern: &str, intensity: &str) -> Result<Value, String> {
        let id = id.trim(); let pattern = pattern.trim().to_ascii_lowercase(); let intensity = intensity.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(pattern.as_str(), "sweep" | "pin" | "arc") { return Err("pattern must be sweep|pin|arc".into()); }
        if !matches!(intensity.as_str(), "light" | "medium" | "heavy") { return Err("intensity must be light|medium|heavy".into()); }
        let payload = format!("coverfire|{id}|{pattern}|{intensity}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"coverfire_hash":hash,"id":id,"pattern":pattern,"intensity":intensity,"technique":"coverfire_latch","not":"ue_unity_cover_fire_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = CoverfireLatch::default(); assert_eq!(b.seal("lane_a","sweep","heavy").unwrap()["pattern"], "sweep"); } }
