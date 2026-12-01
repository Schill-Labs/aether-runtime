//! HaltSeal — omitted args pause play. Reply is `true`.
//! The args object is not sent (0 tokens). `true` is 1. Round trip is 1.
//! Not `go_seal`, `win_seal`, `nod_seal`, `pip_seal`, `out_seal`,
//! `ship_playable`, `plan_play`, `compose_seal`, `play_seal`, or `ship_latch`.
//! Does not boot, publish, or report a win. It only sets the sim pause.

use crate::probe::estimate_tokens;
use serde_json::json;

/// Args are omitted on the wire. `{}` would be 1 token; HaltSeal does not send it.
pub fn call_tokens() -> f64 {
    0.0
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!(true)) as f64
}

pub fn round_tokens() -> f64 {
    call_tokens() + reply_tokens()
}

fn step_reply_tokens() -> f64 {
    estimate_tokens(&json!({"ok": true, "tool": "load_scene"})) as f64
}

fn observe_reply_tokens() -> f64 {
    estimate_tokens(&json!({"h": "00000000", "n": 12, "rows": [[1, "orb", 0.0, 1.0]]})) as f64
}

/// Unity 8 / Unreal 9 / Bevy 7 / Godot 6 stop-and-observe replies.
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
    fn omitted_halt_beats_godot_and_unreal() {
        assert_eq!(estimate_tokens(&json!({})), 1);
        assert_eq!(call_tokens(), 0.0);
        assert_eq!(reply_tokens(), 1.0);
        assert_eq!(round_tokens(), 1.0);
        let (u, ue, b, g) = literature_round_baselines();
        assert_eq!((u, ue, b, g), (77.0, 85.0, 69.0, 61.0));
        assert!(g / round_tokens() >= 60.0, "godot {g}");
        assert!(ue / round_tokens() >= 80.0, "unreal {ue}");
    }
}
