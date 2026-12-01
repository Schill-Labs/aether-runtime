//! GrappleLatch — agent grapple/hook seal (not UE Grapple / Unity hook panels).
//! closes-parity: grappling hook · extends ClimbLatch / VaultLatch / GlideLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct GrappleLatch { pub last_hash: Option<String> }
impl GrappleLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, anchor_key: &str, mode: &str) -> Result<Value, String> {
        let id = id.trim(); let anchor_key = anchor_key.trim(); let mode = mode.trim().to_ascii_lowercase();
        if id.is_empty() || anchor_key.is_empty() { return Err("id and anchor_key required".into()); }
        if !matches!(mode.as_str(), "pull" | "swing" | "zip" | "reel") { return Err("mode must be pull|swing|zip|reel".into()); }
        let payload = format!("grapple|{id}|{anchor_key}|{mode}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"grapple_hash":hash,"id":id,"anchor_key":anchor_key,"mode":mode,"technique":"grapple_latch","not":"ue_grapple_unity_hook_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut g = GrappleLatch::default(); assert_eq!(g.seal("yard_hook","anchor.ledge","zip").unwrap()["mode"], "zip"); } }
