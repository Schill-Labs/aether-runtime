//! FlinchLatch — agent flinch/hitreact seal (not UE HitReact / Unity damage panels).
//! closes-parity: flinch · extends HealLatch / RagdollLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct FlinchLatch { pub last_hash: Option<String> }
impl FlinchLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, region: &str, intensity: &str) -> Result<Value, String> {
        let id = id.trim(); let region = region.trim().to_ascii_lowercase(); let intensity = intensity.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(region.as_str(), "head" | "torso" | "limb") { return Err("region must be head|torso|limb".into()); }
        if !matches!(intensity.as_str(), "light" | "medium" | "heavy") { return Err("intensity must be light|medium|heavy".into()); }
        let payload = format!("flinch|{id}|{region}|{intensity}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"flinch_hash":hash,"id":id,"region":region,"intensity":intensity,"technique":"flinch_latch","not":"ue_hitreact_unity_damage_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut f = FlinchLatch::default(); assert_eq!(f.seal("yard_flinch","torso","medium").unwrap()["region"], "torso"); } }
