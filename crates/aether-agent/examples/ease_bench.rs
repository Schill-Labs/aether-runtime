//! Agent Ease Kit measure — prints one JSON line for `npm run bench:ease`.
use aether_agent::{ease_measure_json, ToolRuntime};
use serde_json::json;

fn main() {
    let mut rt = ToolRuntime::new();
    let boot = rt
        .call("boot_playable", json!({ "goal": "neon yard" }))
        .expect("boot_playable");
    assert_eq!(boot["outer_steps"].as_f64(), Some(1.0));
    assert_eq!(boot["playable"], true);

    // Seed last_error then repair.
    let _ = rt.call("set_transform", json!({ "id": 99999, "x": 1.0 }));
    let heal = rt
        .call("repair_from_error", json!({ "execute": true }))
        .expect("repair");
    assert_eq!(heal["matched"], true);

    let tipped = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(27usize);
    let total = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(96usize);
    let m = ease_measure_json(Some(tipped), Some(total));
    println!("{}", serde_json::to_string(&m).unwrap());
}
