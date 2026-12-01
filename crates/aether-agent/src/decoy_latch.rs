//! DecoyLatch — agent decoy/dummy seal (not UE/Unity decoy panels).
//! closes-parity: decoy · extends DistractLatch / BaitLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct DecoyLatch { pub last_hash: Option<String> }
impl DecoyLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, kind: &str, lifespan: &str) -> Result<Value, String> {
        let id = id.trim(); let kind = kind.trim().to_ascii_lowercase(); let lifespan = lifespan.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(kind.as_str(), "hologram" | "dummy" | "audio") { return Err("kind must be hologram|dummy|audio".into()); }
        if !matches!(lifespan.as_str(), "brief" | "medium" | "long") { return Err("lifespan must be brief|medium|long".into()); }
        let payload = format!("decoy|{id}|{kind}|{lifespan}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"decoy_hash":hash,"id":id,"kind":kind,"lifespan":lifespan,"technique":"decoy_latch","not":"ue_unity_decoy_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = DecoyLatch::default(); assert_eq!(b.seal("d1","hologram","brief").unwrap()["kind"], "hologram"); } }
