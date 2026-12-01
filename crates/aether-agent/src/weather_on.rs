//! WeatherOn — omitted args seal a clear day. Reply is `true`.
//! The argument-free reply has an estimated one token. Competitor values use modeled steps.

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

pub fn modeled_round_estimates() -> (f64, f64, f64, f64) {
    let step = step_reply_tokens();
    let obs = observe_reply_tokens();
    (8.0 * step + obs, 9.0 * step + obs, 7.0 * step + obs, 6.0 * step + obs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_on_modeled_token_estimates() {
        assert_eq!(round_tokens(), 1.0);
        assert_eq!(modeled_round_estimates(), (77.0, 85.0, 69.0, 61.0));
    }
}
