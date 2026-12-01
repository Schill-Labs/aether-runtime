//! RecoverLatch — agent get-up/recover seal (not UE Recover / Unity stun panels).
//! closes-parity: recover · extends RagdollLatch / FlinchLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct RecoverLatch { pub last_hash: Option<String> }
impl RecoverLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, from: &str, speed: &str) -> Result<Value, String> {
        let id = id.trim(); let from = from.trim().to_ascii_lowercase(); let speed = speed.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(from.as_str(), "prone" | "stun" | "ragdoll") { return Err("from must be prone|stun|ragdoll".into()); }
        if !matches!(speed.as_str(), "slow" | "normal" | "fast") { return Err("speed must be slow|normal|fast".into()); }
        let payload = format!("recover|{id}|{from}|{speed}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"recover_hash":hash,"id":id,"from":from,"speed":speed,"technique":"recover_latch","not":"ue_recover_unity_stun_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut r = RecoverLatch::default(); assert_eq!(r.seal("yard_rec","stun","fast").unwrap()["from"], "stun"); } }
