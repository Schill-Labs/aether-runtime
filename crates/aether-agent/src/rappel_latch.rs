//! RappelLatch — agent rappel/descent seal (not UE/Unity rappel panels).
//! closes-parity: rappel · extends ZipLatch / BreachLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct RappelLatch { pub last_hash: Option<String> }
impl RappelLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, height: &str, speed: &str) -> Result<Value, String> {
        let id = id.trim(); let height = height.trim().to_ascii_lowercase(); let speed = speed.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(height.as_str(), "low" | "mid" | "high") { return Err("height must be low|mid|high".into()); }
        if !matches!(speed.as_str(), "slow" | "controlled" | "fast") { return Err("speed must be slow|controlled|fast".into()); }
        let payload = format!("rappel|{id}|{height}|{speed}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"rappel_hash":hash,"id":id,"height":height,"speed":speed,"technique":"rappel_latch","not":"ue_unity_rappel_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = RappelLatch::default(); assert_eq!(b.seal("r1","mid","controlled").unwrap()["height"], "mid"); } }
