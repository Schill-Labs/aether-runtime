//! FinisherLatch — agent finisher seal (not UE Finisher / Unity execute panels).
//! closes-parity: finisher · extends MeleeLatch / CounterLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct FinisherLatch { pub last_hash: Option<String> }
impl FinisherLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, style: &str, from: &str) -> Result<Value, String> {
        let id = id.trim(); let style = style.trim().to_ascii_lowercase(); let from = from.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(style.as_str(), "stealth" | "stun" | "aerial") { return Err("style must be stealth|stun|aerial".into()); }
        if !matches!(from.as_str(), "front" | "back" | "above") { return Err("from must be front|back|above".into()); }
        let payload = format!("finisher|{id}|{style}|{from}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"finisher_hash":hash,"id":id,"style":style,"from":from,"technique":"finisher_latch","not":"ue_finisher_unity_execute_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut f = FinisherLatch::default(); assert_eq!(f.seal("yard_fin","stealth","back").unwrap()["style"], "stealth"); } }
