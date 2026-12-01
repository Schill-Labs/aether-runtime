//! BaitLatch — agent lure seal (not UE Bait / Unity AI lure panels).
//! closes-parity: bait · extends DistractLatch / StealthLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct BaitLatch { pub last_hash: Option<String> }
impl BaitLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, lure: &str, linger: &str) -> Result<Value, String> {
        let id = id.trim(); let lure = lure.trim().to_ascii_lowercase(); let linger = linger.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(lure.as_str(), "food" | "shiny" | "scent") { return Err("lure must be food|shiny|scent".into()); }
        if !matches!(linger.as_str(), "brief" | "normal" | "long") { return Err("linger must be brief|normal|long".into()); }
        let payload = format!("bait|{id}|{lure}|{linger}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"bait_hash":hash,"id":id,"lure":lure,"linger":linger,"technique":"bait_latch","not":"ue_bait_unity_ai_lure_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = BaitLatch::default(); assert_eq!(b.seal("yard_bait","shiny","normal").unwrap()["lure"], "shiny"); } }
