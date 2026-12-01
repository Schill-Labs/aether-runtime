//! HackdoorLatch — agent door-hack seal (not UE/Unity hack panels).
//! closes-parity: hackdoor · extends HackLatch / BreachLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct HackdoorLatch { pub last_hash: Option<String> }
impl HackdoorLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, method: &str, noise: &str) -> Result<Value, String> {
        let id = id.trim(); let method = method.trim().to_ascii_lowercase(); let noise = noise.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(method.as_str(), "spike" | "spoof" | "brute") { return Err("method must be spike|spoof|brute".into()); }
        if !matches!(noise.as_str(), "silent" | "low" | "loud") { return Err("noise must be silent|low|loud".into()); }
        let payload = format!("hackdoor|{id}|{method}|{noise}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"hackdoor_hash":hash,"id":id,"method":method,"noise":noise,"technique":"hackdoor_latch","not":"ue_unity_hack_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = HackdoorLatch::default(); assert_eq!(b.seal("door_x","spike","silent").unwrap()["method"], "spike"); } }
