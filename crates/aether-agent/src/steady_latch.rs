//! SteadyLatch — agent steady-aim seal (not UE Steady / Unity breath panels).
//! closes-parity: steady aim · extends AimLatch / BreathLatch / BraceLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct SteadyLatch { pub last_hash: Option<String> }
impl SteadyLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, hold: &str, sway: &str) -> Result<Value, String> {
        let id = id.trim(); let hold = hold.trim().to_ascii_lowercase(); let sway = sway.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(hold.as_str(), "tap" | "hold" | "lock") { return Err("hold must be tap|hold|lock".into()); }
        if !matches!(sway.as_str(), "wide" | "narrow" | "still") { return Err("sway must be wide|narrow|still".into()); }
        let payload = format!("steady|{id}|{hold}|{sway}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"steady_hash":hash,"id":id,"hold":hold,"sway":sway,"technique":"steady_latch","not":"ue_steady_unity_breath_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut s = SteadyLatch::default(); assert_eq!(s.seal("yard_steady","hold","narrow").unwrap()["sway"], "narrow"); } }
