//! SlideLatch — agent slide/knee-slide seal (not UE Slide / Unity slide panels).
//! closes-parity: combat slide · extends SprintLatch / DashLatch / CrouchLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct SlideLatch { pub last_hash: Option<String> }
impl SlideLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, surface: &str, length: &str) -> Result<Value, String> {
        let id = id.trim(); let surface = surface.trim().to_ascii_lowercase(); let length = length.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(surface.as_str(), "ground" | "ice" | "slope" | "rail") { return Err("surface must be ground|ice|slope|rail".into()); }
        if !matches!(length.as_str(), "short" | "med" | "long") { return Err("length must be short|med|long".into()); }
        let payload = format!("slide|{id}|{surface}|{length}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"slide_hash":hash,"id":id,"surface":surface,"length":length,"technique":"slide_latch","not":"ue_slide_unity_slide_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut s = SlideLatch::default(); assert_eq!(s.seal("yard_knee","ground","med").unwrap()["surface"], "ground"); } }
