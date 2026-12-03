//! FractureLatch — agent fracture/destruct seal (not Chaos Destruction panels).
//!
//! closes-parity: destruction · keep soa_step / world_hash margins.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct FractureLatch {
    pub last_hash: Option<String>,
}

impl FractureLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Fracture recipe: target id + piece count + seed → seal.
    pub fn break_apart(
        &mut self,
        id: &str,
        pieces: u32,
        seed: u64,
    ) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(2..=256).contains(&pieces) {
            return Err("pieces must be 2..256".into());
        }
        let payload = format!("fracture|{id}|{pieces}|{seed}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "fracture_hash": hash,
            "id": id,
            "pieces": pieces,
            "seed": seed,
            "technique": "fracture_latch",
            "not": "chaos_destruction",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn break_ok() {
        let mut f = FractureLatch::default();
        let out = f.break_apart("crate", 8, 42).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["pieces"], 8);
    }
}
