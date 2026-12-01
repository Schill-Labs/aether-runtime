//! QuickswapLatch — agent quick-swap seal (not UE Swap / Unity weapon-switch panels).
//! closes-parity: quickswap · extends HolsterLatch / SlotLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct QuickswapLatch { pub last_hash: Option<String> }
impl QuickswapLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, from_key: &str, to_key: &str) -> Result<Value, String> {
        let id = id.trim(); let from_key = from_key.trim(); let to_key = to_key.trim();
        if id.is_empty() || from_key.is_empty() || to_key.is_empty() { return Err("id, from_key, to_key required".into()); }
        let payload = format!("quickswap|{id}|{from_key}|{to_key}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"quickswap_hash":hash,"id":id,"from_key":from_key,"to_key":to_key,"technique":"quickswap_latch","not":"ue_swap_unity_weapon_switch_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut q = QuickswapLatch::default(); assert_eq!(q.seal("yard_qs","w.pistol","w.rifle").unwrap()["ok"], true); } }
