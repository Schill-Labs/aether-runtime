//! ResupplyLatch — agent ammo/kit resupply seal (not UE/Unity resupply panels).
//! closes-parity: resupply · extends ReloadLatch / InvLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct ResupplyLatch { pub last_hash: Option<String> }
impl ResupplyLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, kit: &str, source: &str) -> Result<Value, String> {
        let id = id.trim(); let kit = kit.trim().to_ascii_lowercase(); let source = source.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(kit.as_str(), "ammo" | "med" | "full") { return Err("kit must be ammo|med|full".into()); }
        if !matches!(source.as_str(), "crate" | "ally" | "cache") { return Err("source must be crate|ally|cache".into()); }
        let payload = format!("resupply|{id}|{kit}|{source}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"resupply_hash":hash,"id":id,"kit":kit,"source":source,"technique":"resupply_latch","not":"ue_unity_resupply_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = ResupplyLatch::default(); assert_eq!(b.seal("box_2","ammo","crate").unwrap()["kit"], "ammo"); } }
