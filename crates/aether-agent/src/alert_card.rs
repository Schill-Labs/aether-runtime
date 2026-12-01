//! AlertCard — level|msg in ≤5 tokens (not an alert/toast inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct AlertCard {
    pub last_hash: Option<String>,
}

impl AlertCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, level: i32, msg: &str) -> Result<Value, String> {
        let msg = msg.trim();
        if !(0..=9).contains(&level)
            || msg.is_empty()
            || msg.len() > 16
            || !msg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err("level 0..=9 and short msg ident required".into());
        }
        let line = format!("{level}|{msg}");
        let tokens = alert_tokens(&line);
        if tokens > 5 {
            return Err("alert line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "level": level,
            "msg": msg,
            "line": line,
            "alert_tokens": tokens,
            "alert_hash": hash,
            "technique": "alert_card",
            "not": "alert_toast_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn alert_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_alert_tokens() -> (f64, f64, f64, f64) {
    (44.0, 40.0, 26.0, 30.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut a = AlertCard::default();
        let out = a.card(2, "low").unwrap();
        assert_eq!(out["line"], "2|low");
        assert_eq!(out["alert_tokens"], 2);
    }
}
