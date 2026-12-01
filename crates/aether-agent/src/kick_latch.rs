//! KickLatch — agent kick seal (not UE Kick / Unity melee panels).
//! closes-parity: kick · extends MeleeLatch / PushLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct KickLatch { pub last_hash: Option<String> }
impl KickLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, style: &str, power: &str) -> Result<Value, String> {
        let id = id.trim(); let style = style.trim().to_ascii_lowercase(); let power = power.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(style.as_str(), "front" | "side" | "round") { return Err("style must be front|side|round".into()); }
        if !matches!(power.as_str(), "light" | "normal" | "heavy") { return Err("power must be light|normal|heavy".into()); }
        let payload = format!("kick|{id}|{style}|{power}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"kick_hash":hash,"id":id,"style":style,"power":power,"technique":"kick_latch","not":"ue_kick_unity_melee_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut k = KickLatch::default(); assert_eq!(k.seal("yard_kick","front","normal").unwrap()["style"], "front"); } }
