//! InterrogateLatch — agent interrogate/convince seal (not UE/Unity dialogue-force panels).
//! closes-parity: interrogate · extends DialogLatch / AiLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct InterrogateLatch { pub last_hash: Option<String> }
impl InterrogateLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, tone: &str, leverage: &str) -> Result<Value, String> {
        let id = id.trim(); let tone = tone.trim().to_ascii_lowercase(); let leverage = leverage.trim().to_ascii_lowercase();
        if id.is_empty() { return Err("id required".into()); }
        if !matches!(tone.as_str(), "calm" | "harsh" | "bluff") { return Err("tone must be calm|harsh|bluff".into()); }
        if !matches!(leverage.as_str(), "evidence" | "threat" | "deal") { return Err("leverage must be evidence|threat|deal".into()); }
        let payload = format!("interrogate|{id}|{tone}|{leverage}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"interrogate_hash":hash,"id":id,"tone":tone,"leverage":leverage,"technique":"interrogate_latch","not":"ue_unity_dialogue_force_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut b = InterrogateLatch::default(); assert_eq!(b.seal("captive_2","calm","evidence").unwrap()["tone"], "calm"); } }
