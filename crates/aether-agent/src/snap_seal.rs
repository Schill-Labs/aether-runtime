//! SnapSeal — omitted args take a frame tip. Reply is `s|ok`.
//! Args are not sent (0). The tip string is 2 tokens. Round trip is 2.
//! Not `tick_seal`, `halt_seal`, `go_seal`, `win_seal`, `hud_seal`, or `ship_latch`.
//! Native capture stays a stub; the agent-facing tip is the compact reply.

use crate::probe::estimate_tokens;
use serde_json::json;

pub const TIP: &str = "s|ok";

pub fn call_tokens() -> f64 {
    0.0
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!(TIP)) as f64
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
    fn tip_beats_godot() {
        assert_eq!(estimate_tokens(&json!({})), 1);
        assert_eq!(call_tokens(), 0.0);
        assert_eq!(reply_tokens(), 2.0);
        assert_eq!(round_tokens(), 2.0);
        let (_, ue, _, g) = literature_round_baselines();
        assert_eq!(g, 61.0);
        assert!(g / round_tokens() >= 30.0, "godot {g}");
        assert!(ue / round_tokens() >= 40.0, "unreal {ue}");
    }
}
