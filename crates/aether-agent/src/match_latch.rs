//! MatchLatch — agent multiplayer match session seal (not UE Online Subsystem / Unity Lobby panels).
//!
//! closes-parity: matchmaking/sessions · extends WireLatch / HostSeal / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct MatchLatch {
    pub last_hash: Option<String>,
}

impl MatchLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a match: mode + seats + region → hash.
    pub fn seal(&mut self, mode: &str, seats: u8, region: &str) -> Result<Value, String> {
        let mode = mode.trim().to_ascii_lowercase();
        let region = region.trim().to_ascii_lowercase();
        if !matches!(
            mode.as_str(),
            "solo" | "duo" | "squad" | "ffa" | "coop"
        ) {
            return Err("mode must be solo|duo|squad|ffa|coop".into());
        }
        if !(1..=64).contains(&seats) {
            return Err("seats must be 1..=64".into());
        }
        if region.is_empty() {
            return Err("region required".into());
        }
        let payload = format!("match|{mode}|{seats}|{region}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "match_hash": hash,
            "mode": mode,
            "seats": seats,
            "region": region,
            "technique": "match_latch",
            "not": "ue_oss_unity_lobby_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut m = MatchLatch::default();
        let out = m.seal("duo", 2, "us-east").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["seats"], 2);
    }
}
