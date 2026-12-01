//! BreachchargeLatch — agent breaching charge seal (not UE/Unity demo panels).
//! closes-parity: breachcharge · extends BreachLatch / PlantLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct BreachchargeLatch { pub last_hash: Option<String> }
impl BreachchargeLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, charge: &str, delay: &str) -> Result<Value, String> {
        let id = id.trim(); let charge = charge.trim().to_ascii_lowercase(); let delay = delay.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(charge.as_str(), "c4" | "frame" | "shotgun") { return Err("charge must be c4|frame|shotgun".into()); }
        if !matches!(delay.as_str(), "instant" | "short" | "long") { return Err("delay must be instant|short|long".into()); }
        let payload = format!("breachcharge|{id}|{charge}|{delay}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"breachcharge_hash":hash,"id":id,"charge":charge,"delay":delay,"technique":"breachcharge_latch","not":"ue_unity_demo_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = BreachchargeLatch::default(); assert_eq!(b.seal("wall_a","c4","short").unwrap()["charge"], "c4"); } }
