//! PierceLatch — agent pierce/penetration seal (not UE Pierce / Unity penetration panels).
//! closes-parity: armor pierce · extends AimLatch / MeleeLatch / ReloadLatch / AAA assist.
use crate::hash::fnv_digest; use serde_json::{json, Value};
#[derive(Debug, Default)] pub struct PierceLatch { pub last_hash: Option<String> }
impl PierceLatch {
    pub fn clear(&mut self) { self.last_hash = None; }
    pub fn seal(&mut self, id: &str, ammo_key: &str, grade: &str) -> Result<Value, String> {
        let id = id.trim(); let ammo_key = ammo_key.trim(); let grade = grade.trim().to_ascii_lowercase();
        if id.is_empty() || ammo_key.is_empty() { return Err("id and ammo_key required".into()); }
        if !matches!(grade.as_str(), "soft" | "hard" | "ap" | "hollow") { return Err("grade must be soft|hard|ap|hollow".into()); }
        let payload = format!("pierce|{id}|{ammo_key}|{grade}"); let hash = fnv_digest(&payload); self.last_hash = Some(hash.clone());
        Ok(json!({"ok":true,"pierce_hash":hash,"id":id,"ammo_key":ammo_key,"grade":grade,"technique":"pierce_latch","not":"ue_pierce_unity_penetration_panels","one_shot":true}))
    }
}
#[cfg(test)] mod tests { use super::*; #[test] fn seal_ok() { let mut p = PierceLatch::default(); assert_eq!(p.seal("yard_ap","ammo.rifle","ap").unwrap()["grade"], "ap"); } }
