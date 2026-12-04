//! plan_act — one call: plan a goal, run the first act, return a compact tip.
//!
//! Not a Godot multi-tool dump. The act's full result stays inside the call.
//! Tip tokens = `estimate_tokens` on `{"a":"load_scene","ok":1}` (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[allow(dead_code)]
pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "neon yard"})) as f64
}

pub fn tip(tool: &str) -> Value {
    json!({"a": tool, "ok": 1})
}




/// First step that is not a look.
pub fn first_act(steps: &[Value]) -> Option<&Value> {
    steps
        .iter()
        .find(|s| {
            let tool = s.get("tool").and_then(|v| v.as_str());
            tool != Some("observe") && tool != Some("plan_act")
        })
}

