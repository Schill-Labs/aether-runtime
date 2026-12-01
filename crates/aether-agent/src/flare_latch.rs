//! FlareLatch — agent illumination flare seal (not UE/Unity flare panels).
//! closes-parity: flare · extends SignalLatch / SmokeLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct FlareLatch { pub last_hash: Option<String> }
impl FlareLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, color: &str, burn: &str) -> Result<Value, String> {
        let id = id.trim(); let color = color.trim().to_ascii_lowercase(); let burn = burn.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(color.as_str(), "white" | "red" | "ir") { return Err("color must be white|red|ir".into()); }
        if !matches!(burn.as_str(), "short" | "medium" | "long") { return Err("burn must be short|medium|long".into()); }
        let payload = format!("flare|{id}|{color}|{burn}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"flare_hash":hash,"id":id,"color":color,"burn":burn,"technique":"flare_latch","not":"ue_unity_flare_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = FlareLatch::default(); assert_eq!(b.seal("f1","red","short").unwrap()["color"], "red"); } }
