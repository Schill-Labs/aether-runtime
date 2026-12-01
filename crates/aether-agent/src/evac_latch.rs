//! EvacLatch — agent civilian-evac seal (not UE/Unity evacuation panels).
//! closes-parity: evac · extends ExtractLatch / EscortLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct EvacLatch { pub last_hash: Option<String> }
impl EvacLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, route: &str, urgency: &str) -> Result<Value, String> {
        let id = id.trim(); let route = route.trim().to_ascii_lowercase(); let urgency = urgency.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(route.as_str(), "main" | "alt" | "rooftop") { return Err("route must be main|alt|rooftop".into()); }
        if !matches!(urgency.as_str(), "calm" | "urgent" | "critical") { return Err("urgency must be calm|urgent|critical".into()); }
        let payload = format!("evac|{id}|{route}|{urgency}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"evac_hash":hash,"id":id,"route":route,"urgency":urgency,"technique":"evac_latch","not":"ue_unity_evac_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = EvacLatch::default(); assert_eq!(b.seal("civ_1","alt","urgent").unwrap()["route"], "alt"); } }
