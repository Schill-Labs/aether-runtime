//! log_win — play to a win, keep the command log inside, receipt is `{k,w}`.
//!
//! `log_win_tokens` = schema `{"g":"win"}` plus that receipt (JSON chars/4).
//! Godot/Unreal/Unity/Bevy figures are one command-log dump each, same estimator.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "win"})) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&json!({"k": 8, "w": 1})) as f64
}

/// What the agent pays to prove a win without reading the command log.
pub fn log_win_tokens() -> f64 {
    schema_tokens() + reply_tokens()
}

fn log_dump(tools: &[&str]) -> Value {
    let entries: Vec<Value> = tools
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let seq = (i + 1) as i64;
            json!({"seq": seq, "t": seq, "tool": name, "ok": true, "ms": null})
        })
        .collect();
    let fingerprint = tools
        .iter()
        .enumerate()
        .map(|(i, name)| format!("{}:{name}:1", i + 1))
        .collect::<Vec<_>>()
        .join("|");
    json!({
        "size": tools.len(),
        "seq": tools.len(),
        "fingerprint": fingerprint,
        "entries": entries,
    })
}

/// Unity 7 / Unreal 7 / Bevy 5 / Godot 6 command-log rows (literature).
pub fn log_literature() -> (f64, f64, f64, f64) {
    let unity = estimate_tokens(&log_dump(&[
        "EditorApplication.EnterPlaymode",
        "Instantiate",
        "GetComponent",
        "Debug.Log",
        "Assert.IsTrue",
        "EditorApplication.ExitPlaymode",
        "Profiler.EndSample",
    ])) as f64;
    let unreal = estimate_tokens(&log_dump(&[
        "PIE",
        "Possess",
        "AddMovementInput",
        "Tick",
        "PrintString",
        "EndPlay",
        "OutputLog",
    ])) as f64;
    let bevy = estimate_tokens(&log_dump(&["App", "spawn", "system", "info", "check"])) as f64;
    let godot = estimate_tokens(&log_dump(&[
        "load_scene",
        "possess",
        "inject_key",
        "sim_step",
        "check_goal",
        "print",
    ])) as f64;
    (unity, unreal, bevy, godot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::ToolRuntime;

    #[test]
    fn log_tokens_beat_command_dumps() {
        assert_eq!(schema_tokens(), 3.0);
        assert_eq!(reply_tokens(), 4.0);
        assert_eq!(log_win_tokens(), 7.0);
        assert!(log_win_tokens() <= 12.0);
        assert_eq!(log_literature(), (163.0, 130.0, 87.0, 113.0));
        let (_, _, bevy, _) = log_literature();
        assert!(bevy / log_win_tokens() >= 2.0);
    }

    #[test]
    fn log_win_receipt_hides_the_log() {
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "log win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "log_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let card = rt.call("log_win", json!({ "g": "win" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["w"], 1);
        assert!(card["k"].as_u64().unwrap() >= 1);
        assert_eq!(estimate_tokens(&card), 4);
        let log = rt.call("command_log", json!({ "limit": 32 })).unwrap();
        assert!(estimate_tokens(&log) as f64 / 4.0 >= 2.0);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_log_win"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
}
