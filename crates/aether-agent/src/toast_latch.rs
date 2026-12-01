//! ToastLatch — agent toast/notification seal (not UE Notification / Unity toast panels).
//!
//! closes-parity: toasts/notifications · extends HudBind / HintLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ToastLatch {
    pub last_hash: Option<String>,
}

impl ToastLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a toast: id + severity + text_key → hash.
    pub fn seal(&mut self, id: &str, severity: &str, text_key: &str) -> Result<Value, String> {
        let id = id.trim();
        let severity = severity.trim().to_ascii_lowercase();
        let text_key = text_key.trim();
        if id.is_empty() || text_key.is_empty() {
            return Err("id and text_key required".into());
        }
        if !matches!(
            severity.as_str(),
            "info" | "success" | "warn" | "error"
        ) {
            return Err("severity must be info|success|warn|error".into());
        }
        let payload = format!("toast|{id}|{severity}|{text_key}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "toast_hash": hash,
            "id": id,
            "severity": severity,
            "text_key": text_key,
            "technique": "toast_latch",
            "not": "ue_notification_unity_toast_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut t = ToastLatch::default();
        let out = t.seal("got_orb", "success", "ui.orb").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["severity"], "success");
    }
}
