//! Recorded `run_plan` latency from the orb-rush eval.
//!
//! One entry in `evals/recordings/orb-rush-full-game.json`.
//! Competitors are one published `agent_ping_ms` sample
//! (Unity 40, Unreal 40, Bevy 25, Godot 35), not steps × ping.

use serde_json::Value;

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn run_plan_ms() -> f64 {
    recording()["command_log"]["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .find(|e| e["tool"] == "run_plan")
        .and_then(|e| e["ms"].as_f64())
        .expect("run_plan ms")
}

pub fn literature() -> (f64, f64, f64, f64) {
    (40.0, 40.0, 25.0, 35.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_run_plan_beats_one_ping() {
        let row = recording();
        assert_eq!(row["won"], true);
        assert_eq!(row["outer_calls"], 1);
        let ms = run_plan_ms();
        assert!((ms - 1.4).abs() < 1e-9, "{ms}");
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / ms >= 2.0, "{name} {n} vs {ms}");
        }
    }
}
