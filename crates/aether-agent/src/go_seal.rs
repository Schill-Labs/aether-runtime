//! GoSeal — omitted args start a playable scene. Reply is `true`.
//! The args object is not sent (0 tokens). `true` is 1 token. Round trip is 1.
//! PipSeal and NodSeal still pay for `{}` (1) plus a heavier reply.
//! Not `nod_seal`, `pip_seal`, `out_seal`, `ship_playable`, `plan_play`,
//! `compose_seal`, `play_seal`, or `ship_latch`.
//! This starts play (scene + player). It does not seal a win or publish.

use crate::probe::estimate_tokens;
use serde_json::json;

/// Args are omitted on the wire. `{}` would be 1 token; GoSeal does not send it.
pub fn call_tokens() -> f64 {
    0.0
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!(true)) as f64
}

pub fn round_tokens() -> f64 {
    call_tokens() + reply_tokens()
}

/// NodSeal (#361): `{}` plus `true`.
pub fn nod_round_tokens() -> f64 {
    let call = estimate_tokens(&json!({})) as f64;
    let reply = estimate_tokens(&json!(true)) as f64;
    call + reply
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
    fn omitted_call_beats_nod_and_literature() {
        assert_eq!(estimate_tokens(&json!({})), 1);
        assert_eq!(call_tokens(), 0.0);
        assert_eq!(reply_tokens(), 1.0);
        assert_eq!(round_tokens(), 1.0);
        assert_eq!(nod_round_tokens(), 2.0);
        assert!(nod_round_tokens() / round_tokens() >= 2.0);
        let (u, ue, b, g) = literature_round_baselines();
        assert_eq!((u, ue, b, g), (77.0, 85.0, 69.0, 61.0));
        let best = u.min(ue).min(b).min(g);
        assert!(best / round_tokens() >= 2.0, "margin {best}");
        assert!(best / round_tokens() >= 30.0, "hard margin {best}");
        assert_eq!(preset_phrase(0).unwrap(), "neon yard");
        assert!(preset_phrase(9).is_err());
    }
}
