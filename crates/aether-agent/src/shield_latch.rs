//! ShieldLatch — agent ballistic shield seal (not UE Shield / Unity block panels).
//! closes-parity: shield · extends CoverLatch / ParryLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct ShieldLatch { pub last_hash: Option<String> }
impl ShieldLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, raise: &str, angle: &str) -> Result<Value, String> {
        let id = id.trim(); let raise = raise.trim().to_ascii_lowercase(); let angle = angle.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(raise.as_str(), "up" | "half" | "down") { return Err("raise must be up|half|down".into()); }
        if !matches!(angle.as_str(), "front" | "left" | "right") { return Err("angle must be front|left|right".into()); }
        let payload = format!("shield|{id}|{raise}|{angle}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"shield_hash":hash,"id":id,"raise":raise,"angle":angle,"technique":"shield_latch","not":"ue_shield_unity_block_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut s = ShieldLatch::default(); assert_eq!(s.seal("yard_shield","up","front").unwrap()["raise"], "up"); } }
