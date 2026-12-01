//! FootLatch — agent footstep/surface seal (not UE Footstep / Unity audio surface panels).
//! closes-parity: footsteps · extends StealthLatch / SoundLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct FootLatch { pub last_hash: Option<String> }
impl FootLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, surface: &str, weight: &str) -> Result<Value, String> {
        let id = id.trim(); let surface = surface.trim().to_ascii_lowercase(); let weight = weight.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(surface.as_str(), "stone" | "dirt" | "metal" | "wood" | "water") { return Err("surface must be stone|dirt|metal|wood|water".into()); }
        if !matches!(weight.as_str(), "light" | "normal" | "heavy") { return Err("weight must be light|normal|heavy".into()); }
        let payload = format!("foot|{id}|{surface}|{weight}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"foot_hash":hash,"id":id,"surface":surface,"weight":weight,"technique":"foot_latch","not":"ue_footstep_unity_surface_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut f = FootLatch::default(); assert_eq!(f.seal("yard_step","stone","normal").unwrap()["surface"], "stone"); } }
