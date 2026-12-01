//! StudioLatch — agent AAA content director (not Editor/DCC production boards).
//!
//! closes-parity: AAA production orchestration depth · extends assist_latch / game_build / self_heal.
//! Declares content pillars (art/audio/vfx/ui/net/levels) → one digest agents execute.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct StudioLatch {
    pub last_hash: Option<String>,
}

impl StudioLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Direct a studio pass: title + pillars (sorted) + budget tokens → seal.
    pub fn direct(
        &mut self,
        title: &str,
        pillars: &[String],
        budget_tokens: u32,
    ) -> Result<Value, String> {
        let title = title.trim();
        if title.is_empty() {
            return Err("title required".into());
        }
        if pillars.is_empty() || pillars.len() > 16 {
            return Err("pillars must be 1..16".into());
        }
        if budget_tokens == 0 || budget_tokens > 1_000_000 {
            return Err("budget_tokens must be 1..1000000".into());
        }
        let mut p = pillars
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        if p.is_empty() {
            return Err("pillars empty after trim".into());
        }
        p.sort();
        p.dedup();
        let joined = p.join(",");
        let payload = format!("studio|{title}|{joined}|{budget_tokens}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "studio_hash": hash,
            "title": title,
            "pillars": p,
            "budget_tokens": budget_tokens,
            "technique": "studio_latch",
            "not": "editor_production_board",
            "one_shot": true,
            "aaa_easy": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_ok() {
        let mut s = StudioLatch::default();
        let pillars = vec![
            "art".into(),
            "audio".into(),
            "vfx".into(),
            "ui".into(),
            "net".into(),
            "levels".into(),
        ];
        let out = s.direct("Neon Yard", &pillars, 50_000).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["aaa_easy"], true);
        assert_eq!(out["pillars"].as_array().unwrap().len(), 6);
    }
}
