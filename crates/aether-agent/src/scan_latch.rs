//! ScanLatch — agent area-scan seal (not UE/Unity scan panels).
//! closes-parity: scan · extends ReconLatch / SpotLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct ScanLatch { pub last_hash: Option<String> }
impl ScanLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, sensor: &str, sweep: &str) -> Result<Value, String> {
        let id = id.trim(); let sensor = sensor.trim().to_ascii_lowercase(); let sweep = sweep.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(sensor.as_str(), "thermal" | "radar" | "optic") { return Err("sensor must be thermal|radar|optic".into()); }
        if !matches!(sweep.as_str(), "narrow" | "wide" | "360") { return Err("sweep must be narrow|wide|360".into()); }
        let payload = format!("scan|{id}|{sensor}|{sweep}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"scan_hash":hash,"id":id,"sensor":sensor,"sweep":sweep,"technique":"scan_latch","not":"ue_unity_scan_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = ScanLatch::default(); assert_eq!(b.seal("scan1","thermal","wide").unwrap()["sensor"], "thermal"); } }
