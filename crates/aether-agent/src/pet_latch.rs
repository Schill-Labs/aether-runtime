//! PetLatch — agent companion/pet seal (not UE Pet / Unity companion panels).
//!
//! closes-parity: companions/pets · extends AiLatch / PartyLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct PetLatch {
    pub last_hash: Option<String>,
}

impl PetLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a pet: id + species_key + bond → hash.
    pub fn seal(&mut self, id: &str, species_key: &str, bond: &str) -> Result<Value, String> {
        let id = id.trim();
        let species_key = species_key.trim();
        let bond = bond.trim().to_ascii_lowercase();
        if id.is_empty() || species_key.is_empty() {
            return Err("id and species_key required".into());
        }
        if !matches!(bond.as_str(), "wild" | "tame" | "loyal" | "bonded") {
            return Err("bond must be wild|tame|loyal|bonded".into());
        }
        let payload = format!("pet|{id}|{species_key}|{bond}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "pet_hash": hash,
            "id": id,
            "species_key": species_key,
            "bond": bond,
            "technique": "pet_latch",
            "not": "ue_pet_unity_companion_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut p = PetLatch::default();
        let out = p.seal("neon_fox", "pet.fox", "loyal").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["bond"], "loyal");
    }
}
