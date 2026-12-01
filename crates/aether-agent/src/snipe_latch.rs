//! SnipeLatch — agent long-range aim seal (not UE Sniper / Unity scope panels).
//! closes-parity: snipe · extends ScopeLatch / SteadyLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct SnipeLatch { pub last_hash: Option<String> }
impl SnipeLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, range: &str, hold: &str) -> Result<Value, String> {
        let id = id.trim(); let range = range.trim().to_ascii_lowercase(); let hold = hold.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(range.as_str(), "mid" | "long" | "extreme") { return Err("range must be mid|long|extreme".into()); }
        if !matches!(hold.as_str(), "breath" | "brace" | "prone") { return Err("hold must be breath|brace|prone".into()); }
        let payload = format!("snipe|{id}|{range}|{hold}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"snipe_hash":hash,"id":id,"range":range,"hold":hold,"technique":"snipe_latch","not":"ue_sniper_unity_scope_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut s = SnipeLatch::default(); assert_eq!(s.seal("yard_snipe","long","brace").unwrap()["range"], "long"); } }
