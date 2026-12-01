//! ProneLatch — agent prone/crawl seal (not UE Prone / Unity stance panels).
//!
//! closes-parity: prone · extends CrouchLatch / StealthLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ProneLatch {
    pub last_hash: Option<String>,
}

impl ProneLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal prone: id + posture + crawl → hash.
    pub fn seal(&mut self, id: &str, posture: &str, crawl: &str) -> Result<Value, String> {
        let id = id.trim();
        let posture = posture.trim().to_ascii_lowercase();
        let crawl = crawl.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(posture.as_str(), "up" | "down" | "low") {
            return Err("posture must be up|down|low".into());
        }
        if !matches!(crawl.as_str(), "still" | "slow" | "fast") {
            return Err("crawl must be still|slow|fast".into());
        }
        let payload = format!("prone|{id}|{posture}|{crawl}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "prone_hash": hash,
            "id": id,
            "posture": posture,
            "crawl": crawl,
            "technique": "prone_latch",
            "not": "ue_prone_unity_stance_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut p = ProneLatch::default();
        let out = p.seal("yard_prone", "down", "slow").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["posture"], "down");
        assert!(out["prone_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_prone_unity_stance_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut p = ProneLatch::default();
        assert!(p.seal("", "down", "slow").is_err());
        assert!(p.seal("x", "stand", "slow").is_err());
        assert!(p.seal("x", "down", "sprint").is_err());
    }
}
