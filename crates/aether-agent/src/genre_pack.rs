//! GenrePack — agent genre recipe kit for AAA slices (not Hub templates / project wizards).
//!
//! closes-parity: AAA genre scaffolding · extends assist_latch / game_build / ease.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct GenrePack {
    pub last_hash: Option<String>,
}

impl GenrePack {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Bind genre kit: genre + kit version → seal with default pillars.
    pub fn bind(&mut self, genre: &str, kit_version: &str) -> Result<Value, String> {
        let genre = genre.trim().to_ascii_lowercase();
        let kit_version = kit_version.trim();
        if genre.is_empty() || kit_version.is_empty() {
            return Err("genre and kit_version required".into());
        }
        let pillars: &[&str] = match genre.as_str() {
            "action" | "fps" | "platformer" | "puzzle" | "racing" | "rpg" => &[
                "levels", "combat_or_core", "art", "audio", "ui", "vfx",
            ],
            _ => return Err("unknown genre (action|fps|platformer|puzzle|racing|rpg)".into()),
        };
        let joined = pillars.join(",");
        let payload = format!("genre|{genre}|{kit_version}|{joined}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "genre_hash": hash,
            "genre": genre,
            "kit_version": kit_version,
            "pillars": pillars,
            "technique": "genre_pack",
            "not": "hub_project_template",
            "one_shot": true,
            "aaa_easy": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_ok() {
        let mut g = GenrePack::default();
        let out = g.bind("action", "1").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["genre"], "action");
    }
}
