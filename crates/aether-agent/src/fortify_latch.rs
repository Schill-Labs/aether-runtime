//! FortifyLatch — agent barricade/fortify seal (not UE/Unity fortify panels).
//! closes-parity: fortify · extends BuildLatch / CoverLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct FortifyLatch { pub last_hash: Option<String> }
impl FortifyLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, piece: &str, strength: &str) -> Result<Value, String> {
        let id = id.trim(); let piece = piece.trim().to_ascii_lowercase(); let strength = strength.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(piece.as_str(), "sandbag" | "board" | "wire") { return Err("piece must be sandbag|board|wire".into()); }
        if !matches!(strength.as_str(), "light" | "medium" | "heavy") { return Err("strength must be light|medium|heavy".into()); }
        let payload = format!("fortify|{id}|{piece}|{strength}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"fortify_hash":hash,"id":id,"piece":piece,"strength":strength,"technique":"fortify_latch","not":"ue_unity_fortify_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = FortifyLatch::default(); assert_eq!(b.seal("window_1","board","medium").unwrap()["piece"], "board"); } }
