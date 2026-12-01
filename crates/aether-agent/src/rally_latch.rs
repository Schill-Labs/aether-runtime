//! RallyLatch — agent squad rally seal (not UE/Unity rally panels).
//!
//! closes-parity: rally · extends PartyLatch / MarkLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct RallyLatch {
    pub last_hash: Option<String>,
}

impl RallyLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal rally: id + form + hold → hash.
    pub fn seal(&mut self, id: &str, form: &str, hold: &str) -> Result<Value, String> {
        let id = id.trim();
        let form = form.trim().to_ascii_lowercase();
        let hold = hold.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(form.as_str(), "tight" | "loose" | "line") {
            return Err("form must be tight|loose|line".into());
        }
        if !matches!(hold.as_str(), "brief" | "hold" | "move") {
            return Err("hold must be brief|hold|move".into());
        }
        let payload = format!("rally|{id}|{form}|{hold}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "rally_hash": hash,
            "id": id,
            "form": form,
            "hold": hold,
            "technique": "rally_latch",
            "not": "ue_unity_rally_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = RallyLatch::default();
        let out = b.seal("point_r", "tight", "hold").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["form"], "tight");
        assert!(out["rally_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_rally_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = RallyLatch::default();
        assert!(b.seal("", "tight", "hold").is_err());
        assert!(b.seal("x", "circle", "hold").is_err());
        assert!(b.seal("x", "tight", "forever").is_err());
    }
}
