//! StackupLatch — agent door-stack seal (not UE/Unity stack panels).
//! closes-parity: stackup · extends BreachLatch / ClearLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct StackupLatch { pub last_hash: Option<String> }
impl StackupLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, side: &str, order: &str) -> Result<Value, String> {
        let id = id.trim(); let side = side.trim().to_ascii_lowercase(); let order = order.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(side.as_str(), "left" | "right" | "both") { return Err("side must be left|right|both".into()); }
        if !matches!(order.as_str(), "tight" | "loose" | "stagger") { return Err("order must be tight|loose|stagger".into()); }
        let payload = format!("stackup|{id}|{side}|{order}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"stackup_hash":hash,"id":id,"side":side,"order":order,"technique":"stackup_latch","not":"ue_unity_stack_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = StackupLatch::default(); assert_eq!(b.seal("door1","left","tight").unwrap()["side"], "left"); } }
