//! InvCard — slot|item|n in ≤5 tokens (not an inventory panel dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct InvCard {
    pub last_hash: Option<String>,
}

impl InvCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, slot: i32, item: &str, n: i32) -> Result<Value, String> {
        let item = item.trim();
        if !(0..=99).contains(&slot)
            || !(0..=999).contains(&n)
            || item.is_empty()
            || item.len() > 16
            || !item.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err("slot, item ident, and n required".into());
        }
        let line = format!("{slot}|{item}|{n}");
        let tokens = inv_tokens(&line);
        if tokens > 5 {
            return Err("inv line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "slot": slot,
            "item": item,
            "n": n,
            "line": line,
            "inv_tokens": tokens,
            "inv_hash": hash,
            "technique": "inv_card",
            "not": "inventory_panel_dump",
            "one_shot": true,
        }))
    }
}

pub fn inv_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_inv_tokens() -> (f64, f64, f64, f64) {
    (90.0, 84.0, 50.0, 62.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_three_fields() {
        let mut i = InvCard::default();
        let out = i.card(1, "potion", 2).unwrap();
        assert_eq!(out["line"], "1|potion|2");
        assert_eq!(out["inv_tokens"], 3);
    }
}
