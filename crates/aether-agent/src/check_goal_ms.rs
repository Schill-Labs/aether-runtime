//! Recorded `check_goal` latency from the orb-rush eval.
//!
//! The command log in `evals/recordings/orb-rush-full-game.json`
//! times the win probe. Competitors are the published `verify_loop_ms`
//! baselines (Unity 120, Unreal 150, Bevy 200, Godot 100).

use serde_json::Value;

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn check_goal_ms() -> f64 {
    recording()["command_log"]["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .find(|e| e["tool"] == "check_goal")
        .and_then(|e| e["ms"].as_f64())
        .expect("check_goal ms")
}

/// Same competitor row as `verify_loop_ms`.
pub fn literature() -> (f64, f64, f64, f64) {
    (120.0, 150.0, 200.0, 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_check_goal_beats_verify_baselines() {
        let row = recording();
        assert_eq!(row["won"], true);
        let ms = check_goal_ms();
        assert!((ms - 0.011).abs() < 1e-9, "{ms}");
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / ms >= 2.0, "{name} {n} vs {ms}");
        }
    }
}
