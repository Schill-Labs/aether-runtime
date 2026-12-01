//! Recorded `query` time from the orb-rush eval.
//!
//! Sum of every `query` entry in
//! `evals/recordings/orb-rush-full-game.json`.
//! Competitors are the published `agent_observe_latency_ms` row
//! (Unity 50, Unreal 50, Bevy 30, Godot 45).

use serde_json::Value;

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

pub fn query_ms() -> f64 {
    recording()["command_log"]["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .filter(|e| e["tool"] == "query")
        .map(|e| e["ms"].as_f64().unwrap_or(0.0))
        .sum()
}

pub fn literature() -> (f64, f64, f64, f64) {
    (50.0, 50.0, 30.0, 45.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_queries_beat_observe_baselines() {
        let row = recording();
        assert_eq!(row["won"], true);
        let n = row["command_log"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["tool"] == "query")
            .count();
        assert_eq!(n, 2);
        let ms = query_ms();
        assert!((ms - 0.069).abs() < 1e-9, "{ms}");
        let (u, ue, b, g) = literature();
        for (name, v) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(v / ms >= 2.0, "{name} {v} vs {ms}");
        }
    }
}
