//! InterceptLatch — agent intercept/cut-off seal (not UE/Unity intercept panels).
//! closes-parity: intercept · extends FlankLatch / AmbushLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct InterceptLatch { pub last_hash: Option<String> }
impl InterceptLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, vector: &str, speed: &str) -> Result<Value, String> {
        let id = id.trim(); let vector = vector.trim().to_ascii_lowercase(); let speed = speed.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(vector.as_str(), "cut" | "pinch" | "chase") { return Err("vector must be cut|pinch|chase".into()); }
        if !matches!(speed.as_str(), "walk" | "run" | "sprint") { return Err("speed must be walk|run|sprint".into()); }
        let payload = format!("intercept|{id}|{vector}|{speed}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"intercept_hash":hash,"id":id,"vector":vector,"speed":speed,"technique":"intercept_latch","not":"ue_unity_intercept_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = InterceptLatch::default(); assert_eq!(b.seal("route_b","cut","run").unwrap()["vector"], "cut"); } }
