//! ScanLatch — agent scan/ping-reveal seal (not UE Scan / Unity reveal panels).
//! closes-parity: scan/reveal · extends RadarLatch / MarkLatch / PhotoLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct ScanLatch { pub last_hash: Option<String> }
impl ScanLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, radius_key: &str, filter: &str) -> Result<Value, String> {
        let id = id.trim(); let radius_key = radius_key.trim(); let filter = filter.trim().to_ascii_lowercase();
        if id.is_empty() || radius_key.is_empty() { return Err("id and radius_key required".into()); }
        if !matches!(filter.as_str(), "all" | "enemy" | "loot" | "quest") { return Err("filter must be all|enemy|loot|quest".into()); }
        let payload = format!("scan|{id}|{radius_key}|{filter}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"scan_hash":hash,"id":id,"radius_key":radius_key,"filter":filter,"technique":"scan_latch","not":"ue_scan_unity_reveal_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut s = ScanLatch::default(); assert_eq!(s.seal("yard_pulse","rad.near","enemy").unwrap()["filter"], "enemy"); } }
