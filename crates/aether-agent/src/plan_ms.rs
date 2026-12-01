//! Recorded `plan` latency from the orb-rush eval.
//!
//! First command-log entry in
//! `evals/recordings/orb-rush-full-game.json`.
//! Competitors are one published `agent_ping_ms` sample
//! (Unity 40, Unreal 40, Bevy 25, Godot 35).

use serde_json::Value;

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn plan_ms() -> f64 {
    recording()["command_log"]["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .find(|e| e["tool"] == "plan")
        .and_then(|e| e["ms"].as_f64())
        .expect("plan ms")
}

pub fn literature() -> (f64, f64, f64, f64) {
    (40.0, 40.0, 25.0, 35.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_plan_beats_one_ping() {
        let row = recording();
        assert_eq!(row["won"], true);
        let ms = plan_ms();
        assert!((ms - 0.428).abs() < 1e-9, "{ms}");
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / ms >= 2.0, "{name} {n} vs {ms}");
        }
    }
}
