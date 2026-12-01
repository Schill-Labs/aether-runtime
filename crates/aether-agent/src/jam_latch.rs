//! JamLatch — agent weapon-jam seal (not UE Jam / Unity malfunction panels).
//! closes-parity: jam · extends ReloadLatch / AimLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct JamLatch { pub last_hash: Option<String> }
impl JamLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, severity: &str, clear: &str) -> Result<Value, String> {
        let id = id.trim(); let severity = severity.trim().to_ascii_lowercase(); let clear = clear.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(severity.as_str(), "soft" | "hard" | "fail") { return Err("severity must be soft|hard|fail".into()); }
        if !matches!(clear.as_str(), "tap" | "rack" | "field") { return Err("clear must be tap|rack|field".into()); }
        let payload = format!("jam|{id}|{severity}|{clear}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"jam_hash":hash,"id":id,"severity":severity,"clear":clear,"technique":"jam_latch","not":"ue_jam_unity_malfunction_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut j = JamLatch::default(); assert_eq!(j.seal("yard_jam","soft","rack").unwrap()["clear"], "rack"); } }
