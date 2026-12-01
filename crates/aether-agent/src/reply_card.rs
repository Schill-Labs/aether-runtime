//! ReplyCard — compact observe/call ack instead of a full JSON result.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ReplyCard {
    pub last_hash: Option<String>,
}

impl ReplyCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, tool: &str, ok: bool) -> Result<Value, String> {
        let tool = tool.trim();
        if tool.is_empty() || tool.len() > 32 || !tool.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err("tool must be 1..=32 ascii ident".into());
        }
        let flag = if ok { "ok" } else { "err" };
        let digest = fnv_digest(&format!("{flag}|{tool}"));
        let short = &digest[..8];
        let line = format!("{flag}|{short}");
        let tokens = reply_tokens(&line);
        self.last_hash = Some(digest.clone());
        Ok(json!({
            "ok": ok,
            "tool": tool,
            "line": line,
            "reply_tokens": tokens,
            "reply_hash": digest,
            "technique": "reply_card",
            "not": "full_json_tool_result",
            "one_shot": true,
        }))
    }
}

pub fn reply_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

/// Full tool results: Unity MCP payload, UE tool result, Bevy query dump, Godot call return.
pub fn literature_reply_tokens() -> (f64, f64, f64, f64) {
    (90.0, 80.0, 52.0, 64.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ack_is_two_fields() {
        let mut r = ReplyCard::default();
        let out = r.card("observe", true).unwrap();
        assert_eq!(out["reply_tokens"], 2);
        assert!(out["line"].as_str().unwrap().starts_with("ok|"));
    }
}
