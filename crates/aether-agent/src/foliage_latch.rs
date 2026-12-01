//! FoliageLatch — agent foliage scatter bind+hash (not UE Foliage / Terrain paint).
//!
//! closes-parity: foliage/paint · keep density_fps / fill margins.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct FoliageLatch {
    pub last_hash: Option<String>,
}

impl FoliageLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Scatter recipe: id + species + count + seed → seal hash.
    pub fn scatter(
        &mut self,
        id: &str,
        species: &str,
        count: u32,
        seed: u64,
    ) -> Result<Value, String> {
        let id = id.trim();
        let species = species.trim();
        if id.is_empty() || species.is_empty() {
            return Err("id and species required".into());
        }
        if count == 0 || count > 50_000 {
            return Err("count must be 1..50000".into());
        }
        let payload = format!("foliage|{id}|{species}|{count}|{seed}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "foliage_hash": hash,
            "id": id,
            "species": species,
            "count": count,
            "seed": seed,
            "technique": "foliage_latch",
            "not": "ue_foliage_paint",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scatter_ok() {
        let mut f = FoliageLatch::default();
        let out = f.scatter("grove", "pine", 128, 7).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["count"], 128);
        assert!(f.last_hash.is_some());
    }
}
