//! ExfilLatch — agent extraction-route seal (not UE/Unity exfil panels).
//! closes-parity: exfil · extends ExtractLatch / EvacLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct ExfilLatch { pub last_hash: Option<String> }
impl ExfilLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, route: &str, cover: &str) -> Result<Value, String> {
        let id = id.trim(); let route = route.trim().to_ascii_lowercase(); let cover = cover.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(route.as_str(), "roof" | "sewer" | "street") { return Err("route must be roof|sewer|street".into()); }
        if !matches!(cover.as_str(), "none" | "smoke" | "dark") { return Err("cover must be none|smoke|dark".into()); }
        let payload = format!("exfil|{id}|{route}|{cover}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"exfil_hash":hash,"id":id,"route":route,"cover":cover,"technique":"exfil_latch","not":"ue_unity_exfil_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = ExfilLatch::default(); assert_eq!(b.seal("lz1","roof","smoke").unwrap()["route"], "roof"); } }
