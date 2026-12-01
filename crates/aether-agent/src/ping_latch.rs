//! PingLatch — agent world ping/marker seal (not UE Ping / Unity ping widgets).
//!
//! closes-parity: pings/comms markers · extends MapLatch / PartyLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct PingLatch {
    pub last_hash: Option<String>,
}

impl PingLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a ping: kind + target + from → hash.
    pub fn seal(&mut self, kind: &str, target: &str, from: &str) -> Result<Value, String> {
        let kind = kind.trim().to_ascii_lowercase();
        let target = target.trim();
        let from = from.trim();
        if !matches!(
            kind.as_str(),
            "danger" | "loot" | "go" | "look" | "help" | "enemy"
        ) {
            return Err("kind must be danger|loot|go|look|help|enemy".into());
        }
        if target.is_empty() || from.is_empty() {
            return Err("target and from required".into());
        }
        let payload = format!("ping|{kind}|{target}|{from}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "ping_hash": hash,
            "kind": kind,
            "target": target,
            "from": from,
            "technique": "ping_latch",
            "not": "ue_unity_ping_widgets",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut p = PingLatch::default();
        let out = p.seal("loot", "chest_a", "player").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["kind"], "loot");
    }
}
