//! SpotLatch — agent spot/callout seal (not UE Spot / Unity ping panels).
//! closes-parity: spot · extends PingLatch / MarkLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct SpotLatch { pub last_hash: Option<String> }
impl SpotLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, target_key: &str, urgency: &str) -> Result<Value, String> {
        let id = id.trim(); let target_key = target_key.trim(); let urgency = urgency.trim().to_ascii_lowercase();
        if id.is_empty() || target_key.is_empty() { return Err("id and target_key required".into()); }
        if !matches!(urgency.as_str(), "soft" | "normal" | "urgent") { return Err("urgency must be soft|normal|urgent".into()); }
        let payload = format!("spot|{id}|{target_key}|{urgency}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"spot_hash":hash,"id":id,"target_key":target_key,"urgency":urgency,"technique":"spot_latch","not":"ue_spot_unity_ping_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut s = SpotLatch::default(); assert_eq!(s.seal("yard_spot","enemy.a","urgent").unwrap()["urgency"], "urgent"); } }
