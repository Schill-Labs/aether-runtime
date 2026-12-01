//! PlantLatch — agent plant/deploy seal (not UE Placeable / Unity deploy panels).
//! closes-parity: plant · extends InteractLatch / ThrowLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct PlantLatch { pub last_hash: Option<String> }
impl PlantLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, item_key: &str, surface: &str) -> Result<Value, String> {
        let id = id.trim(); let item_key = item_key.trim(); let surface = surface.trim().to_ascii_lowercase();
        if id.is_empty() || item_key.is_empty() { return Err("id and item_key required".into()); }
        if !matches!(surface.as_str(), "floor" | "wall" | "ceiling") { return Err("surface must be floor|wall|ceiling".into()); }
        let payload = format!("plant|{id}|{item_key}|{surface}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"plant_hash":hash,"id":id,"item_key":item_key,"surface":surface,"technique":"plant_latch","not":"ue_placeable_unity_deploy_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut p = PlantLatch::default(); assert_eq!(p.seal("yard_plant","prop.mine","floor").unwrap()["surface"], "floor"); } }
