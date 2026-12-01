//! OpCard — one opcode line instead of a full JSON tool-call body.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct OpCard {
    pub last_hash: Option<String>,
}

impl OpCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, op: &str, arg: &str) -> Result<Value, String> {
        let op = op.trim();
        let arg = arg.trim();
        if !ident(op) || !ident(arg) {
            return Err("op and arg must be 1..=32 ascii idents".into());
        }
        let line = format!("{op}|{arg}");
        let tokens = call_tokens(&line);
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "op": op,
            "arg": arg,
            "line": line,
            "call_tokens": tokens,
            "op_hash": hash,
            "technique": "op_card",
            "not": "json_tool_call_body",
            "one_shot": true,
        }))
    }
}

fn ident(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn call_tokens(line: &str) -> u32 {
    line.split_whitespace().filter(|w| !w.is_empty()).count() as u32
}

/// Per-call JSON bodies: Unity MCP, UE tool call, Bevy system invoke, Godot callv.
pub fn literature_call_tokens() -> (f64, f64, f64, f64) {
    (48.0, 40.0, 28.0, 34.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_line_is_one_token() {
        let mut o = OpCard::default();
        let out = o.card("spawn", "orb").unwrap();
        assert_eq!(out["call_tokens"], 1);
        assert_eq!(out["line"], "spawn|orb");
    }
}
