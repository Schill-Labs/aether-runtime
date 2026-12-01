//! BasementLatch — agent basement seal (not UE/Unity CQB panels).
//! closes-parity: basement · extends StairwellLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct BasementLatch { pub last_hash: Option<String> }
impl BasementLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, layout: &str, threat: &str) -> Result<Value, String> {
        let id = id.trim(); let layout = layout.trim().to_ascii_lowercase(); let threat = threat.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(layout.as_str(), "open" | "rooms" | "tunnel") { return Err("layout must be open|rooms|tunnel".into()); }
        if !matches!(threat.as_str(), "clear" | "hold" | "hostile") { return Err("threat must be clear|hold|hostile".into()); }
        let payload = format!("basement|{id}|{layout}|{threat}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"basement_hash":hash,"id":id,"layout":layout,"threat":threat,"technique":"basement_latch","not":"ue_unity_cqb_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = BasementLatch::default(); assert_eq!(b.seal("b1","rooms","clear").unwrap()["layout"], "rooms"); } }
