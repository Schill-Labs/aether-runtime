//! CoverLatch — agent cover/combat stance seal (not UE Cover system / Unity cover panels).
//!
//! closes-parity: cover/combat AI · extends AiLatch / DriveLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CoverLatch {
    pub last_hash: Option<String>,
}

impl CoverLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal cover: id + stance + facing → hash.
    pub fn seal(&mut self, id: &str, stance: &str, facing: &str) -> Result<Value, String> {
        let id = id.trim();
        let stance = stance.trim().to_ascii_lowercase();
        let facing = facing.trim();
        if id.is_empty() || facing.is_empty() {
            return Err("id and facing required".into());
        }
        if !matches!(
            stance.as_str(),
            "full" | "half" | "crouch" | "blind" | "none"
        ) {
            return Err("stance must be full|half|crouch|blind|none".into());
        }
        let payload = format!("cover|{id}|{stance}|{facing}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "cover_hash": hash,
            "id": id,
            "stance": stance,
            "facing": facing,
            "technique": "cover_latch",
            "not": "ue_unity_cover_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut c = CoverLatch::default();
        let out = c.seal("crate_a", "half", "north").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["stance"], "half");
    }
}
