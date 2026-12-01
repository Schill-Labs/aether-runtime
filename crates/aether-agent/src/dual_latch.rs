//! DualLatch — agent dual-wield seal (not UE DualWield / Unity dual panels).
//! closes-parity: dual wield · extends AimLatch / MeleeLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct DualLatch { pub last_hash: Option<String> }
impl DualLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, primary: &str, secondary: &str) -> Result<Value, String> {
        let id = id.trim(); let primary = primary.trim(); let secondary = secondary.trim();
        if id.is_empty() || primary.is_empty() || secondary.is_empty() { return Err("id, primary, secondary required".into()); }
        let payload = format!("dual|{id}|{primary}|{secondary}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"dual_hash":hash,"id":id,"primary":primary,"secondary":secondary,"technique":"dual_latch","not":"ue_dualwield_unity_dual_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut d = DualLatch::default(); assert_eq!(d.seal("yard_dual","w.pistol","w.knife").unwrap()["ok"], true); } }
