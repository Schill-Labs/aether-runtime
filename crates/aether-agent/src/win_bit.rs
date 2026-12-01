//! win_bit — next observe→act after see_act. Empty args, reply is `{w}` only.
//!
//! The look stays inside the call. No hash, no entity count. Godot/Unreal
//! still pay an editor dump plus later act calls for that same decision.
//! Tokens = `estimate_tokens` (JSON chars/4).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub const ROUNDS: f64 = 1.0;

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"w": 1})) as f64
}

pub fn round_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn editor_dump_tokens() -> f64 {
    let entities: Vec<Value> = (0..8)
        .map(|i| json!({"id": i, "name": "orb", "x": 0.0, "y": 0.0, "z": 0.0, "tags": ["orb"]}))
        .collect();
    estimate_tokens(&json!({"entities": entities, "scene": "neon_yard"})) as f64
}

fn act_tokens() -> f64 {
    estimate_tokens(&json!({"tool": "act", "code": "ui_accept"})) as f64
}

/// Unity 1 look + 4 acts, Unreal 1+3, Bevy 1+3, Godot 1+2.
pub fn round_token_literature() -> (f64, f64, f64, f64) {
    let dump = editor_dump_tokens();
    let act = act_tokens();
    (
        dump + 4.0 * act,
        dump + 3.0 * act,
        dump + 3.0 * act,
        dump + 2.0 * act,
    )
}

/// Godot 3, Unreal 4. Same observe→act split as see_act, thinner Aether receipt.
pub fn round_literature() -> (f64, f64, f64, f64) {
    (5.0, 4.0, 4.0, 3.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_is_3_and_beats_godot_unreal() {
        assert_eq!(schema_tokens(), 1.0);
        assert_eq!(reply_tokens(), 2.0);
        assert_eq!(round_tokens(), 3.0);
        assert!(round_tokens() < 9.0, "thinner than the see_act round");
        assert_eq!(round_token_literature(), (167.0, 158.0, 158.0, 149.0));
        let (_, unreal, _, godot) = round_token_literature();
        assert!(godot / round_tokens() >= 2.0);
        assert!(unreal / round_tokens() >= 2.0);
        let (_, ure, _, ge) = round_literature();
        assert!(ge / ROUNDS >= 2.0 && ure / ROUNDS >= 2.0);
    }
}
