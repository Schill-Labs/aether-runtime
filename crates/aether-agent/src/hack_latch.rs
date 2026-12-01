//! HackLatch — agent hack/breach seal (not UE Hack / Unity minigame panels).
//! closes-parity: hacking · extends InteractLatch / GateLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct HackLatch { pub last_hash: Option<String> }
impl HackLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, target_key: &str, difficulty: &str) -> Result<Value, String> {
        let id = id.trim(); let target_key = target_key.trim(); let difficulty = difficulty.trim().to_ascii_lowercase();
        if id.is_empty() || target_key.is_empty() { return Err("id and target_key required".into()); }
        if !matches!(difficulty.as_str(), "easy" | "normal" | "hard" | "elite") { return Err("difficulty must be easy|normal|hard|elite".into()); }
        let payload = format!("hack|{id}|{target_key}|{difficulty}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"hack_hash":hash,"id":id,"target_key":target_key,"difficulty":difficulty,"technique":"hack_latch","not":"ue_hack_unity_minigame_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut h = HackLatch::default(); assert_eq!(h.seal("yard_term","prop.term","normal").unwrap()["ok"], true); } }
