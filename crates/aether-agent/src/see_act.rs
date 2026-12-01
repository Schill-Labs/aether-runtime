//! see_act — one outer round: look, then act. The digest never leaves the call.
//!
//! Possess→win stays `plan_play`. This is the observe→act round that used to be
//! a digest reply plus another tool. Godot/Unreal figures are literature call
//! counts, each charged with `estimate_tokens` (one editor dump + later acts).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub const ROUNDS: f64 = 1.0;

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"a": "go"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"w": 1, "h": "00000000"})) as f64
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

/// Same split, counted as outer rounds. Godot 3, Unreal 4.
pub fn round_literature() -> (f64, f64, f64, f64) {
    (5.0, 4.0, 4.0, 3.0)
}

pub fn reply(won: i64, hash: &str) -> Value {
    json!({"w": won, "h": hash})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_round_beats_godot_and_unreal() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 6.0);
        assert_eq!(round_tokens(), 9.0);
        assert!(schema_tokens() <= 15.0);
        assert_eq!(round_token_literature(), (167.0, 158.0, 158.0, 149.0));
        assert_eq!(round_literature(), (5.0, 4.0, 4.0, 3.0));
        let (_, unreal, _, godot) = round_token_literature();
        assert!(godot / round_tokens() >= 2.0);
        assert!(unreal / round_tokens() >= 2.0);
        let (_, ure, _, ge) = round_literature();
        assert!(ge / ROUNDS >= 2.0 && ure / ROUNDS >= 2.0);
    }
}
