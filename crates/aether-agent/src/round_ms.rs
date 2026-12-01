//! Recorded milliseconds of the orb-rush eval command log.
//!
//! Sum of `command_log.entries[].ms` in
//! `evals/recordings/orb-rush-full-game.json` (plan, run_plan, the
//! harness queries, check_goal, scorecard, list_catalog).
//! Competitors are the published `agent_ping_ms` baselines times
//! `steps_literature` — one editor health-check per literature step.

use crate::ease::steps_literature;
use serde_json::Value;

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn round_ms() -> f64 {
    recording()["command_log"]["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| e["ms"].as_f64().unwrap_or(0.0))
        .sum()
}

/// Unity 40 / Unreal 40 / Bevy 25 / Godot 35 — the `agent_ping_ms` row.
pub fn literature() -> (f64, f64, f64, f64) {
    let (u, ue, b, g) = steps_literature();
    (u * 40.0, ue * 40.0, b * 25.0, g * 35.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_log_beats_ping_times_steps() {
        let row = recording();
        assert_eq!(row["won"], true);
        assert_eq!(row["outer_calls"], 1);
        let entries = row["command_log"]["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 7);
        let ms = round_ms();
        assert!((ms - 3.389).abs() < 1e-6, "{ms}");
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / ms >= 2.0, "{name} {n} vs {ms}");
        }
    }
}
