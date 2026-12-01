//! NodSeal — ship path + publish, reply is the win bit `true`.
//! Canonical call is `{}`. Round-trip is call tokens + `true`.
//! Not pip_seal, out_seal, ship_playable, compose_seal, play_seal, or ship_latch.
//! The hash stays on `world_hash`; this one-shot only answers whether the loop sealed.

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

/// PipSeal (#355): empty call plus a worst-case 10-digit hash number.
pub fn pip_round_tokens() -> f64 {
    let call = estimate_tokens(&json!({})) as f64;
    let reply = estimate_tokens(&json!(u32::MAX)) as f64;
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
    fn win_bit_beats_pip_hash_2x() {
        assert_eq!(call_tokens(), 1.0);
        assert_eq!(reply_tokens(), 1.0);
        assert_eq!(round_tokens(), 2.0);
        assert_eq!(pip_round_tokens(), 4.0);
        assert!(pip_round_tokens() / round_tokens() >= 2.0);
        let (u, ue, b, g) = literature_round_baselines();
        assert_eq!((u, ue, b, g), (77.0, 85.0, 69.0, 61.0));
        let best = u.min(ue).min(b).min(g);
        assert!(best / round_tokens() >= 2.0, "margin {best}");
        assert_eq!(preset_phrase(0).unwrap(), "neon yard");
        assert!(preset_phrase(9).is_err());
    }
}
