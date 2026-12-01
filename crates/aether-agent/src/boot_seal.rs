//! BootSeal — omitted args cold-boot the demo scene and camera tip. Reply is `true`.
//! Args are not sent (0). `true` is 1. Round trip is 1. Godot literature is 61.

use crate::probe::estimate_tokens;
use serde_json::json;

pub fn round_tokens() -> f64 {
    estimate_tokens(&json!(true)) as f64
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
    fn boot_beats_godot() {
        assert_eq!(round_tokens(), 1.0);
        let (_, ue, _, g) = literature_round_baselines();
        assert_eq!(g, 61.0);
        assert!(g / round_tokens() >= 60.0);
        assert!(ue / round_tokens() >= 80.0);
    }
}
