//! BraceLatch — agent brace/ADS stability seal (not UE Brace / Unity stability panels).
//! closes-parity: weapon brace · extends AimLatch / CoverLatch / PierceLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct BraceLatch { pub last_hash: Option<String> }
impl BraceLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, support: &str, stability: &str) -> Result<Value, String> {
        let id = id.trim(); let support = support.trim().to_ascii_lowercase(); let stability = stability.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(support.as_str(), "hip" | "shoulder" | "bipod" | "wall") { return Err("support must be hip|shoulder|bipod|wall".into()); }
        if !matches!(stability.as_str(), "loose" | "steady" | "locked") { return Err("stability must be loose|steady|locked".into()); }
        let payload = format!("brace|{id}|{support}|{stability}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"brace_hash":hash,"id":id,"support":support,"stability":stability,"technique":"brace_latch","not":"ue_brace_unity_stability_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = BraceLatch::default(); assert_eq!(b.seal("yard_rest","wall","steady").unwrap()["support"], "wall"); } }
