//! RowCard — one entity row `id|x|z` instead of a full observe/inspector object.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct RowCard {
    pub last_hash: Option<String>,
}

impl RowCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, id: i32, x: i32, z: i32) -> Result<Value, String> {
        if id < 0 {
            return Err("id must be >= 0".into());
        }
        let row = format!("{id}|{x}|{z}");
        let tokens = row_tokens(&row);
        let hash = fnv_digest(&row);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "id": id,
            "row": row,
            "row_tokens": tokens,
            "row_hash": hash,
            "technique": "row_card",
            "not": "entity_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn row_tokens(row: &str) -> u32 {
    row.split('|').filter(|w| !w.is_empty()).count() as u32
}

/// Entity dumps: Unity inspector, UE actor details, Bevy query row, Godot node.
pub fn literature_row_tokens() -> (f64, f64, f64, f64) {
    (80.0, 72.0, 44.0, 56.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_is_three_fields() {
        let mut r = RowCard::default();
        let out = r.card(7, 1, 2).unwrap();
        assert_eq!(out["row"], "7|1|2");
        assert_eq!(out["row_tokens"], 3);
    }
}
