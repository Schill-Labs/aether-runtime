//! AtticLatch — agent attic seal (not UE/Unity CQB panels).
//! closes-parity: attic · extends RooftopLatch / AAA assist.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct AtticLatch {
    pub last_hash: Option<String>,
}

impl AtticLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, id: &str, access: &str, light: &str) -> Result<Value, String> {
        let id = id.trim();
        let access = access.trim().to_ascii_lowercase();
        let light = light.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(access.as_str(), "hatch" | "stair" | "ladder") {
            return Err("access must be hatch|stair|ladder".into());
        }
        if !matches!(light.as_str(), "dark" | "dim" | "day") {
            return Err("light must be dark|dim|day".into());
        }
        let payload = format!("attic|{id}|{access}|{light}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "attic_hash": hash,
            "id": id,
            "access": access,
            "light": light,
            "technique": "attic_latch",
            "not": "ue_unity_cqb_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = AtticLatch::default();
        assert_eq!(b.seal("a1", "hatch", "dark").unwrap()["access"], "hatch");
    }

    #[test]
    fn reject_bad_access() {
        let mut b = AtticLatch::default();
        assert!(b.seal("a1", "door", "dark").is_err());
    }
}
