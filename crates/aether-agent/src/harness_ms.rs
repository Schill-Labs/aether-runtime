//! Harness tail of the orb-rush command log.
//!
//! `scorecard` and `list_catalog` in
//! `evals/recordings/orb-rush-full-game.json`.
//! Competitors are one published `agent_ping_ms` sample
//! (Unity 40, Unreal 40, Bevy 25, Godot 35).

use serde_json::Value;

const RECORDING: &str = include_str!("../../../evals/recordings/orb-rush-full-game.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("orb-rush recording")
}

fn tool_ms(name: &str) -> f64 {
    recording()["command_log"]["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .find(|e| e["tool"] == name)
        .and_then(|e| e["ms"].as_f64())
        .unwrap_or_else(|| panic!("{name} ms"))
}

pub fn scorecard_ms() -> f64 {
    tool_ms("scorecard")
}

pub fn catalog_ms() -> f64 {
    tool_ms("list_catalog")
}

pub fn literature() -> (f64, f64, f64, f64) {
    (40.0, 40.0, 25.0, 35.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_harness_tail_beats_one_ping() {
        assert_eq!(recording()["won"], true);
        let score = scorecard_ms();
        let cat = catalog_ms();
        assert!((score - 1.361).abs() < 1e-9, "{score}");
        assert!((cat - 0.12).abs() < 1e-9, "{cat}");
        let (u, ue, b, g) = literature();
        for (label, ms) in [("scorecard", score), ("list_catalog", cat)] {
            for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
                assert!(n / ms >= 2.0, "{label} {name} {n} vs {ms}");
            }
        }
    }
}
