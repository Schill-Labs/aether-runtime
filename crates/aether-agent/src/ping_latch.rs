//! PingLatch — agent ping/sonar seal (not UE/Unity ping panels).
//! closes-parity: ping · extends SpotLatch / ScanLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct PingLatch { pub last_hash: Option<String> }
impl PingLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, medium: &str, reach: &str) -> Result<Value, String> {
        let id = id.trim(); let medium = medium.trim().to_ascii_lowercase(); let reach = reach.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(medium.as_str(), "sonar" | "lidar" | "radio") { return Err("medium must be sonar|lidar|radio".into()); }
        if !matches!(reach.as_str(), "short" | "medium" | "long") { return Err("reach must be short|medium|long".into()); }
        let payload = format!("ping|{id}|{medium}|{reach}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"ping_hash":hash,"id":id,"medium":medium,"reach":reach,"technique":"ping_latch","not":"ue_unity_ping_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = PingLatch::default(); assert_eq!(b.seal("p1","sonar","short").unwrap()["medium"], "sonar"); } }
