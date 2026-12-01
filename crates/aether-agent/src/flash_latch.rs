//! FlashLatch — agent flashlight seal (not UE Flashlight / Unity light panels).
//! closes-parity: flashlight · extends AimLatch / ScanLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct FlashLatch { pub last_hash: Option<String> }
impl FlashLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, power: &str, color: &str) -> Result<Value, String> {
        let id = id.trim(); let power = power.trim().to_ascii_lowercase(); let color = color.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(power.as_str(), "off" | "low" | "high") { return Err("power must be off|low|high".into()); }
        if !matches!(color.as_str(), "white" | "warm" | "uv") { return Err("color must be white|warm|uv".into()); }
        let payload = format!("flash|{id}|{power}|{color}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"flash_hash":hash,"id":id,"power":power,"color":color,"technique":"flash_latch","not":"ue_flashlight_unity_light_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut f = FlashLatch::default(); assert_eq!(f.seal("yard_flash","high","white").unwrap()["power"], "high"); } }
