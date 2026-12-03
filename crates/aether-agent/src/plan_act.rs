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

pub fn tip_tokens() -> f64 {
    estimate_tokens(&tip("load_scene")) as f64
}

fn dump_one() -> f64 {
    estimate_tokens(&json!({"tool": "load_scene", "scene": "res://neon_yard.tscn", "ok": true})) as f64
}

/// Unity 4 / Unreal 5 / Bevy 3 / Godot 3 tool-result rows (literature counts).
pub fn dump_literature() -> (f64, f64, f64, f64) {
    let one = dump_one();
    (4.0 * one, 5.0 * one, 3.0 * one, 3.0 * one)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tip_is_at_most_12_and_beats_godot_dump() {
        assert_eq!(schema_tokens(), 5.0);
        assert_eq!(tip_tokens(), 7.0);
        assert!(tip_tokens() <= 12.0);
        assert_eq!(dump_literature(), (64.0, 80.0, 48.0, 48.0));
        let (_, _, _, godot) = dump_literature();
        assert!(godot / tip_tokens() >= 2.0);
    }
}
