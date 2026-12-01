//! EcsPack — agent ECS composition pack seal (not DOTS/Mass panel packs).
//!
//! closes-parity: ECS packs depth · extends agent_ecs_catalog / ecs_maturity.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct EcsPack {
    pub last_hash: Option<String>,
}

impl EcsPack {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal an ECS pack: id + component names → hash.
    pub fn seal(&mut self, id: &str, components: &[String]) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if components.is_empty() || components.len() > 128 {
            return Err("components must be 1..128".into());
        }
        let mut c = components
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        if c.is_empty() {
            return Err("components empty after trim".into());
        }
        c.sort();
        c.dedup();
        let joined = c.join(",");
        let payload = format!("ecs_pack|{id}|{joined}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "ecs_pack_hash": hash,
            "id": id,
            "component_count": c.len(),
            "technique": "ecs_pack",
            "not": "dots_mass_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut e = EcsPack::default();
        let comps = vec!["Transform".into(), "Velocity".into(), "Health".into()];
        let out = e.seal("combatant", &comps).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["component_count"], 3);
    }
}
