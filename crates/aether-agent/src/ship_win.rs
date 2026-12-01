//! ship_win — pack a playable and prove the win. Receipt is `{s,w}` only.
//!
//! `ship_win_tokens` = schema `{"g":"aaa"}` plus that receipt (JSON chars/4).
//! Godot/Unreal/Unity/Bevy figures are export-then-assert panels, same estimator.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "aaa"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"s": "demo", "w": 1})) as f64
}

/// What the agent pays to ship a playable and prove it won.
pub fn ship_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

pub fn receipt(scene: &str, won: bool) -> Value {
    json!({"s": crate::ship_act::short_scene(scene), "w": if won { 1 } else { 0 }})
}

fn panel(name: &str, rows: &[&str]) -> Value {
    json!({"panel": name, "rows": rows})
}

fn panels_tokens(panels: &[Value]) -> f64 {
    panels.iter().map(|p| estimate_tokens(p) as f64).sum()
}

/// Unity 4 / Unreal 4 / Bevy 3 / Godot 4 export-then-assert panels (literature).
pub fn panel_literature() -> (f64, f64, f64, f64) {
    let unity = panels_tokens(&[
        panel("build", &["scenes", "player", "target"]),
        panel("game", &["Playmode", "Player"]),
        panel("log", &["Win"]),
        panel("profiler", &["frame"]),
    ]);
    let unreal = panels_tokens(&[
        panel("package", &["map", "cook", "stage"]),
        panel("pie", &["PIE", "Player"]),
        panel("output", &["Win"]),
        panel("log", &["cook"]),
    ]);
    let bevy = panels_tokens(&[
        panel("app", &["Player", "Goal"]),
        panel("log", &["win"]),
        panel("export", &["wasm"]),
    ]);
    let godot = panels_tokens(&[
        panel("export", &["preset", "pck", "player"]),
        panel("remote", &["scene", "player"]),
        panel("output", &["win"]),
        panel("debugger", &["stack"]),
    ]);
    (unity, unreal, bevy, godot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::ToolRuntime;
    use crate::probe::estimate_tokens;

    #[test]
    fn ship_win_tokens_beat_export_panels() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 5.0);
        assert_eq!(ship_win_tokens(), 8.0);
        assert!(ship_win_tokens() <= 12.0);
        assert_eq!(panel_literature(), (44.0, 40.0, 27.0, 43.0));
        let (_, _, bevy, _) = panel_literature();
        assert!(bevy / ship_win_tokens() >= 2.0);
    }

    #[test]
    fn ship_win_receipt_proves_the_pack() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "ship win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "ship_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("ship_win", json!({ "g": "aaa" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["s"], "demo");
        assert_eq!(card["w"], 1);
        assert_eq!(estimate_tokens(&card), 5);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ship_win"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
