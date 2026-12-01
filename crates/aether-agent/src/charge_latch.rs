//! ChargeLatch — agent charge/rush seal (not UE Charge / Unity rush panels).
//! closes-parity: charge · extends DashLatch / MeleeLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct ChargeLatch { pub last_hash: Option<String> }
impl ChargeLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, distance: &str, impact: &str) -> Result<Value, String> {
        let id = id.trim(); let distance = distance.trim().to_ascii_lowercase(); let impact = impact.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(distance.as_str(), "short" | "medium" | "long") { return Err("distance must be short|medium|long".into()); }
        if !matches!(impact.as_str(), "soft" | "hard" | "break") { return Err("impact must be soft|hard|break".into()); }
        let payload = format!("charge|{id}|{distance}|{impact}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"charge_hash":hash,"id":id,"distance":distance,"impact":impact,"technique":"charge_latch","not":"ue_charge_unity_rush_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut c = ChargeLatch::default(); assert_eq!(c.seal("yard_rush","medium","hard").unwrap()["distance"], "medium"); } }
