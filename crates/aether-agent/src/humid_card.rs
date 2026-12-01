//! HumidCard — tip schema `humid|n`.
//! Omitted args seal n=1. Reply is `{"humid": n}` (3 tokens, ceiling 5).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn level(args: &Value) -> Result<i64, String> {
    let obj = match args {
        Value::Null => return Ok(1),
        Value::Object(map) if map.is_empty() => return Ok(1),
        Value::Object(map) => map,
        _ => return Err("humid takes n".into()),
    };
    if obj.len() != 1 || !obj.contains_key("n") {
        return Err("humid takes n".into());
    }
    let n = obj.get("n").and_then(|v| v.as_i64()).ok_or_else(|| "n must be int".to_string())?;
    if !(0..=9).contains(&n) {
        return Err("n out of range".into());
    }
    Ok(n)
}

pub fn tip(n: i64) -> Value {
    json!({ "humid": n })
}

pub fn round_tokens() -> f64 {
    estimate_tokens(&tip(1)) as f64
}

fn step_reply_tokens() -> f64 {
    estimate_tokens(&json!({"ok": true, "tool": "load_scene"})) as f64
}

fn observe_reply_tokens() -> f64 {
    estimate_tokens(&json!({"h": "00000000", "n": 12, "rows": [[1, "orb", 0.0, 1.0]]})) as f64
}

pub fn literature_round_baselines() -> (f64, f64, f64, f64) {
    let step = step_reply_tokens();
    let obs = observe_reply_tokens();
    (8.0 * step + obs, 9.0 * step + obs, 7.0 * step + obs, 6.0 * step + obs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn humid_tip_is_at_most_five_tokens() {
        assert_eq!(tip(1), json!({ "humid": 1 }));
        let tokens = round_tokens();
        assert!(tokens <= 5.0, "{tokens}");
        assert_eq!(tokens, 3.0);
        let (_, ue, _, g) = literature_round_baselines();
        assert_eq!(g, 61.0);
        assert!(g / tokens >= 2.0);
        assert!(ue / tokens >= 2.0);
    }
}
