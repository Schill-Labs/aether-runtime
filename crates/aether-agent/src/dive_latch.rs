//! DiveLatch — agent combat dive seal (not UE Dive / Unity dive panels).
//! closes-parity: dive · extends DashLatch / RollLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct DiveLatch { pub last_hash: Option<String> }
impl DiveLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, direction: &str, land: &str) -> Result<Value, String> {
        let id = id.trim(); let direction = direction.trim().to_ascii_lowercase(); let land = land.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(direction.as_str(), "forward" | "left" | "right" | "back") { return Err("direction must be forward|left|right|back".into()); }
        if !matches!(land.as_str(), "prone" | "kneel" | "stand") { return Err("land must be prone|kneel|stand".into()); }
        let payload = format!("dive|{id}|{direction}|{land}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"dive_hash":hash,"id":id,"direction":direction,"land":land,"technique":"dive_latch","not":"ue_dive_unity_dive_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut d = DiveLatch::default(); assert_eq!(d.seal("yard_dive","forward","prone").unwrap()["land"], "prone"); } }
