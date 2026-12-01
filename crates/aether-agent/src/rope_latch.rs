//! RopeLatch — agent rope swing seal (not UE Rope / Unity swing panels).
//! closes-parity: rope · extends GrappleLatch / ZipLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct RopeLatch { pub last_hash: Option<String> }
impl RopeLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, anchor_key: &str, swing: &str) -> Result<Value, String> {
        let id = id.trim(); let anchor_key = anchor_key.trim(); let swing = swing.trim().to_ascii_lowercase();
        if id.is_empty() || anchor_key.is_empty() { return Err("id and anchor_key required".into()); }
        if !matches!(swing.as_str(), "short" | "arc" | "long") { return Err("swing must be short|arc|long".into()); }
        let payload = format!("rope|{id}|{anchor_key}|{swing}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"rope_hash":hash,"id":id,"anchor_key":anchor_key,"swing":swing,"technique":"rope_latch","not":"ue_rope_unity_swing_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut r = RopeLatch::default(); assert_eq!(r.seal("yard_rope","anchor.a","arc").unwrap()["swing"], "arc"); } }
