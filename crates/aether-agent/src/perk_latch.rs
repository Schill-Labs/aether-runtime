//! PerkLatch — agent progression/perk seal (not UE Skill Tree / Unity talent panels).
//!
//! closes-parity: progression · extends AbilitySeal / QuestLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct PerkLatch {
    pub last_hash: Option<String>,
}

impl PerkLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a perk tree node: id + tree + rank → hash.
    pub fn seal(&mut self, id: &str, tree: &str, rank: u8) -> Result<Value, String> {
        let id = id.trim();
        let tree = tree.trim();
        if id.is_empty() || tree.is_empty() {
            return Err("id and tree required".into());
        }
        if rank == 0 || rank > 10 {
            return Err("rank must be 1..=10".into());
        }
        let payload = format!("perk|{id}|{tree}|{rank}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "perk_hash": hash,
            "id": id,
            "tree": tree,
            "rank": rank,
            "technique": "perk_latch",
            "not": "ue_skill_tree_unity_talent_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut p = PerkLatch::default();
        let out = p.seal("dash_boost", "mobility", 2).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["rank"], 2);
        assert!(out["perk_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_skill_tree_unity_talent_panels");
    }

    #[test]
    fn refuse_bad_rank() {
        let mut p = PerkLatch::default();
        assert!(p.seal("dash", "mobility", 0).is_err());
    }
}
