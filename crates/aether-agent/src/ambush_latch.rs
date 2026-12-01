//! AmbushLatch — agent ambush seal (not UE/Unity ambush AI panels).
//! closes-parity: ambush · extends StealthLatch / OverwatchLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct AmbushLatch { pub last_hash: Option<String> }
impl AmbushLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, setup: &str, trigger: &str) -> Result<Value, String> {
        let id = id.trim();
        let setup = match setup.trim().to_ascii_lowercase().as_str() {
            "l" => "L",
            "v" => "V",
            "linear" => "linear",
            _ => return Err("setup must be L|V|linear".into()),
        };
        let trigger = trigger.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(trigger.as_str(), "contact" | "timer" | "signal") { return Err("trigger must be contact|timer|signal".into()); }
        let payload = format!("ambush|{id}|{setup}|{trigger}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"ambush_hash":hash,"id":id,"setup":setup,"trigger":trigger,"technique":"ambush_latch","not":"ue_unity_ambush_ai_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = AmbushLatch::default(); assert_eq!(b.seal("choke_1","L","contact").unwrap()["setup"], "L"); } }
