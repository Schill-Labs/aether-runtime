//! AmmoCard — mag|reserve in ≤5 tokens (not an ammo HUD inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct AmmoCard {
    pub last_hash: Option<String>,
}

impl AmmoCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, mag: i32, reserve: i32) -> Result<Value, String> {
        if !(0..=999).contains(&mag) || !(0..=999).contains(&reserve) {
            return Err("mag and reserve must be 0..=999".into());
        }
        let line = format!("{mag}|{reserve}");
        let tokens = ammo_tokens(&line);
        if tokens > 5 {
            return Err("ammo line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "mag": mag,
            "reserve": reserve,
            "line": line,
            "ammo_tokens": tokens,
            "ammo_hash": hash,
            "technique": "ammo_card",
            "not": "ammo_hud_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn ammo_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_ammo_tokens() -> (f64, f64, f64, f64) {
    (36.0, 32.0, 22.0, 26.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut a = AmmoCard::default();
        let out = a.card(12, 30).unwrap();
        assert_eq!(out["line"], "12|30");
        assert_eq!(out["ammo_tokens"], 2);
    }
}
