//! Path length from the nav/physics eval recording.
//!
//! `evals/recordings/nav-physics-playable.json` followed a navmesh
//! and moved the world hash. `path_length` is that recorded hop count.
//! Competitors are `steps_literature`: outer editor steps before a path
//! exists. Lower is better.

use crate::ease::steps_literature;
use serde_json::Value;

const RECORDING: &str = include_str!("../../../evals/recordings/nav-physics-playable.json");

fn recording() -> Value {
    serde_json::from_str(RECORDING).expect("nav-physics recording")
}

pub fn path_hops() -> f64 {
    recording()["path_length"].as_u64().expect("path_length") as f64
}

pub fn literature() -> (f64, f64, f64, f64) {
    steps_literature()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_path_is_two_hops_and_moves_hash() {
        let row = recording();
        assert_eq!(row["pass"], true);
        assert_eq!(row["path_follow_ok"], true);
        assert_eq!(row["path_via"], "navmesh");
        assert_ne!(row["world_hash_before"], row["world_hash_after"]);
        assert_eq!(path_hops(), 2.0);
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / path_hops() >= 2.0, "{name} {n}");
        }
    }
}
