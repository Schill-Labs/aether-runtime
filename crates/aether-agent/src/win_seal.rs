//! WinSeal — `{}` then the observe won bit, nothing else.
//! Call `{}` is 1 token. `true` is 1. Round trip is 2.
//! Not `go_seal`, `nod_seal`, `pip_seal`, `out_seal`, `ship_playable`,
//! `plan_play`, `compose_seal`, `play_seal`, or `ship_latch`.
//! Does not publish. The reply is `check_goal`'s won flag.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn call_args() -> Value {
    json!({})
}

pub fn call_tokens() -> f64 {
    estimate_tokens(&call_args()) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!(true)) as f64
}

pub fn round_tokens() -> f64 {
    call_tokens() + reply_tokens()
}

/// A lost observe is `false` (5 chars → 2 tokens). Round trip stays 3.
pub fn lost_round_tokens() -> f64 {
    call_tokens() + estimate_tokens(&json!(false)) as f64
}

pub fn preset_phrase(i: u64) -> Result<&'static str, String> {
    match i {
        0 => Ok("neon yard"),
        1 => Ok("ember field"),
        2 => Ok("vault"),
        3 => Ok("arena"),
        4 => Ok("atrium"),
        5 => Ok("agent demo"),
        _ => Err("i must be 0..=5".into()),
    }
}

fn step_reply_tokens() -> f64 {
    estimate_tokens(&json!({"ok": true, "tool": "load_scene"})) as f64
}

fn observe_reply_tokens() -> f64 {
    estimate_tokens(&json!({"h": "00000000", "n": 12, "rows": [[1, "orb", 0.0, 1.0]]})) as f64
}

/// Unity 8 / Unreal 9 / Bevy 7 / Godot 6 boot-publish replies, plus one observe dump.
pub fn literature_round_baselines() -> (f64, f64, f64, f64) {
    let step = step_reply_tokens();
    let obs = observe_reply_tokens();
    (
        8.0 * step + obs,
        9.0 * step + obs,
        7.0 * step + obs,
        6.0 * step + obs,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn won_bit_beats_godot_and_unreal() {
        assert_eq!(call_tokens(), 1.0);
        assert_eq!(reply_tokens(), 1.0);
        assert_eq!(round_tokens(), 2.0);
        assert_eq!(lost_round_tokens(), 3.0);
        let (u, ue, b, g) = literature_round_baselines();
        assert_eq!((u, ue, b, g), (77.0, 85.0, 69.0, 61.0));
        assert!(g / round_tokens() >= 30.0, "godot {g}");
        assert!(ue / round_tokens() >= 40.0, "unreal {ue}");
        assert!(g / lost_round_tokens() >= 20.0, "lost still beats godot");
        assert_eq!(preset_phrase(0).unwrap(), "neon yard");
        assert!(preset_phrase(9).is_err());
    }
}
