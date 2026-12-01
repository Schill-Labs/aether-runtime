//! CounterLatch — agent counter/riposte seal (not UE Counter / Unity combat panels).
//! closes-parity: counter · extends ParryLatch / MeleeLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct CounterLatch { pub last_hash: Option<String> }
impl CounterLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, window: &str, style: &str) -> Result<Value, String> {
        let id = id.trim(); let window = window.trim().to_ascii_lowercase(); let style = style.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(window.as_str(), "tight" | "normal" | "wide") { return Err("window must be tight|normal|wide".into()); }
        if !matches!(style.as_str(), "riposte" | "deflect" | "throw") { return Err("style must be riposte|deflect|throw".into()); }
        let payload = format!("counter|{id}|{window}|{style}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"counter_hash":hash,"id":id,"window":window,"style":style,"technique":"counter_latch","not":"ue_counter_unity_combat_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut c = CounterLatch::default(); assert_eq!(c.seal("yard_ctr","normal","riposte").unwrap()["style"], "riposte"); } }
