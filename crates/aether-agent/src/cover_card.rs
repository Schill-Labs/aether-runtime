//! CoverCard — cover|ok in ≤5 tokens (not a cover-volume inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CoverCard {
    pub last_hash: Option<String>,
}

impl CoverCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, cover: &str, ok: bool) -> Result<Value, String> {
        let cover = cover.trim();
        if cover.is_empty()
            || cover.len() > 16
            || !cover.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err("cover ident required".into());
        }
        let flag = if ok { 1 } else { 0 };
        let line = format!("{cover}|{flag}");
        let tokens = cover_tokens(&line);
        if tokens > 5 {
            return Err("cover line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": ok,
            "cover": cover,
            "line": line,
            "cover_tokens": tokens,
            "cover_hash": hash,
            "technique": "cover_card",
            "not": "cover_volume_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn cover_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_cover_tokens() -> (f64, f64, f64, f64) {
    (62.0, 56.0, 34.0, 40.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = CoverCard::default();
        let out = c.card("low", true).unwrap();
        assert_eq!(out["line"], "low|1");
        assert_eq!(out["cover_tokens"], 2);
    }
}
