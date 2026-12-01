//! ZipLatch — agent zipline seal (not UE Zipline / Unity cable panels).
//! closes-parity: zipline · extends TravelLatch / GrappleLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct ZipLatch { pub last_hash: Option<String> }
impl ZipLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, line_key: &str, speed: &str) -> Result<Value, String> {
        let id = id.trim(); let line_key = line_key.trim(); let speed = speed.trim().to_ascii_lowercase();
        if id.is_empty() || line_key.is_empty() { return Err("id and line_key required".into()); }
        if !matches!(speed.as_str(), "slow" | "normal" | "fast") { return Err("speed must be slow|normal|fast".into()); }
        let payload = format!("zip|{id}|{line_key}|{speed}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"zip_hash":hash,"id":id,"line_key":line_key,"speed":speed,"technique":"zip_latch","not":"ue_zipline_unity_cable_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut z = ZipLatch::default(); assert_eq!(z.seal("yard_zip","line.a","normal").unwrap()["speed"], "normal"); } }
