//! StairwellLatch — agent stairwell seal (not UE/Unity CQB panels).
//! closes-parity: stairwell · extends HallclearLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct StairwellLatch { pub last_hash: Option<String> }
impl StairwellLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, direction: &str, cover: &str) -> Result<Value, String> {
        let id = id.trim(); let direction = direction.trim().to_ascii_lowercase(); let cover = cover.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(direction.as_str(), "up" | "down" | "both") { return Err("direction must be up|down|both".into()); }
        if !matches!(cover.as_str(), "open" | "rail" | "solid") { return Err("cover must be open|rail|solid".into()); }
        let payload = format!("stairwell|{id}|{direction}|{cover}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"stairwell_hash":hash,"id":id,"direction":direction,"cover":cover,"technique":"stairwell_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = StairwellLatch::default(); assert_eq!(b.seal("s1","up","rail").unwrap()["direction"], "up"); } }
