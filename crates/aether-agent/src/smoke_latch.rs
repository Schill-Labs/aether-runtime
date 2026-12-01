//! SmokeLatch — agent smoke-screen seal (not UE/Unity smoke panels).
//! closes-parity: smoke · extends DistractLatch / CoverLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct SmokeLatch { pub last_hash: Option<String> }
impl SmokeLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, density: &str, drift: &str) -> Result<Value, String> {
        let id = id.trim(); let density = density.trim().to_ascii_lowercase(); let drift = drift.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(density.as_str(), "thin" | "medium" | "thick") { return Err("density must be thin|medium|thick".into()); }
        if !matches!(drift.as_str(), "still" | "light" | "heavy") { return Err("drift must be still|light|heavy".into()); }
        let payload = format!("smoke|{id}|{density}|{drift}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"smoke_hash":hash,"id":id,"density":density,"drift":drift,"technique":"smoke_latch","not":"ue_unity_smoke_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = SmokeLatch::default(); assert_eq!(b.seal("s1","thick","light").unwrap()["density"], "thick"); } }
