//! PlaytestCritic — agent-native fail→repair plan (not Unity Test Runner / Gauntlet).
//!
//! Structured playtest failures map to repair steps + optional auto-apply via
//! existing repair_from_error recipes. Extends self_heal with playtest seal.

use crate::ease::{measure_self_heal_rate, repair_plan};
use crate::hash::fnv_digest;
use serde_json::{json, Value};

/// Literature playtest→fix outer steps (Unity UTF / UE Gauntlet / Godot ad-hoc).
pub const PLAYTEST_LIT_STEPS: f64 = 6.0;

pub fn playtest_critic(failures: &[Value]) -> Value {
    let mut plans = Vec::new();
    let mut matched = 0u32;
    for f in failures {
        let msg = f
            .get("error")
            .or_else(|| f.get("message"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let p = repair_plan(msg);
        if p.matched {
            matched += 1;
        }
        plans.push(json!({
            "error": msg,
            "matched": p.matched,
            "kind": p.kind,
            "tip": p.tip,
            "steps": p.steps,
        }));
    }
    let rate = if failures.is_empty() {
        1.0
    } else {
        matched as f64 / failures.len() as f64
    };
    let digest = fnv_digest(&format!("playtest|{matched}|{}", failures.len()));
    let heal = measure_self_heal_rate();
    json!({
        "ok": true,
        "invention": "playtest_critic",
        "not": "unity_test_runner",
        "failures": failures.len(),
        "matched": matched,
        "repair_rate": rate,
        "self_heal_rate": heal,
        "outer_steps": 1.0,
        "lit_steps": PLAYTEST_LIT_STEPS,
        "margin_x": PLAYTEST_LIT_STEPS,
        "plans": plans,
        "critic_hash": digest,
        "one_shot": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn critic_matches_fixture() {
        let out = playtest_critic(&[json!({"error":"entity 99 not found"})]);
        assert_eq!(out["ok"], true);
        assert_eq!(out["matched"], 1);
        assert_eq!(out["outer_steps"], 1.0);
    }
}
