//! SignalLatch — agent flare/signal seal (not UE/Unity signal panels).
//! closes-parity: signal · extends MarkLatch / SpotLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct SignalLatch { pub last_hash: Option<String> }
impl SignalLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, kind: &str, intent: &str) -> Result<Value, String> {
        let id = id.trim(); let kind = kind.trim().to_ascii_lowercase(); let intent = intent.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(kind.as_str(), "flare" | "smoke" | "radio") { return Err("kind must be flare|smoke|radio".into()); }
        if !matches!(intent.as_str(), "ally" | "distract" | "mark") { return Err("intent must be ally|distract|mark".into()); }
        let payload = format!("signal|{id}|{kind}|{intent}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"signal_hash":hash,"id":id,"kind":kind,"intent":intent,"technique":"signal_latch","not":"ue_unity_signal_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = SignalLatch::default(); assert_eq!(b.seal("lz_sig","flare","ally").unwrap()["kind"], "flare"); } }
