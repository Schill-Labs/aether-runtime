//! SceneCard — name|count in ≤5 tokens (not a hierarchy/outliner dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct SceneCard {
    pub last_hash: Option<String>,
}

impl SceneCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, name: &str, n: i32) -> Result<Value, String> {
        let name = name.trim();
        if name.is_empty()
            || name.len() > 16
            || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            || !(0..=999).contains(&n)
        {
            return Err("name ident and n 0..=999 required".into());
        }
        let line = format!("{name}|{n}");
        let tokens = scene_tokens(&line);
        if tokens > 5 {
            return Err("scene line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "name": name,
            "n": n,
            "line": line,
            "scene_tokens": tokens,
            "scene_hash": hash,
            "technique": "scene_card",
            "not": "hierarchy_outliner_dump",
            "one_shot": true,
        }))
    }
}

pub fn scene_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

/// Scene dumps: Unity hierarchy, UE outliner, Bevy world query, Godot scene tree.
pub fn literature_scene_tokens() -> (f64, f64, f64, f64) {
    (140.0, 120.0, 80.0, 96.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut s = SceneCard::default();
        let out = s.card("neon", 3).unwrap();
        assert_eq!(out["line"], "neon|3");
        assert_eq!(out["scene_tokens"], 2);
    }
}
