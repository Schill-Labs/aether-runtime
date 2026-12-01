//! AAA vertical-slice eval harness — ready before invent merges.
//!
//! Run: `cargo test -p aether-agent --test eval_aaa_slice -- --nocapture`
//! npm: `npm run eval:aaa-slice`
//!
//! Path (≤6 outer calls when tip has invents):
//!   genre_pack → assist_latch → assist_apply → content_weave → slice_gate → ship_artifact
//! Skips the full seal path with a clear message when tools are not on tip yet.
//! Always asserts `agent_game_build` tip margins (beats_all / 1.0).

use aether_agent::{ToolRuntime, NATIVE_DONE};
use serde_json::json;

const AAA_TOOLS: &[&str] = &[
    "genre_pack",
    "assist_latch",
    "assist_apply",
    "content_weave",
    "slice_gate",
    "ship_artifact",
];

fn native_has(name: &str) -> bool {
    NATIVE_DONE.iter().any(|t| *t == name)
}

fn missing_aaa_tools() -> Vec<&'static str> {
    AAA_TOOLS
        .iter()
        .copied()
        .filter(|t| !native_has(t))
        .collect()
}

fn assert_agent_game_build_held(rt: &mut ToolRuntime) {
    let sc = rt.call("scorecard", json!({})).unwrap();
    let axes = sc["axes"].as_array().expect("scorecard axes");
    let game_build = axes
        .iter()
        .find(|a| a["axis"] == "agent_game_build")
        .expect("agent_game_build axis");
    assert_eq!(
        game_build["beats_all"], true,
        "agent_game_build must stay beats_all"
    );
    assert!(
        (game_build["aether"].as_f64().unwrap() - 1.0).abs() < 1e-9,
        "agent_game_build aether index must stay 1.0"
    );
}

#[test]
fn eval_aaa_slice() {
    let mut rt = ToolRuntime::new();
    let missing = missing_aaa_tools();
    if !missing.is_empty() {
        println!(
            "SKIP eval_aaa_slice: AAA invent tools not on tip yet: {missing:?}. \
             Merge genre_pack / assist_latch / assist_apply / content_weave / slice_gate / ship_artifact, then re-run."
        );
        assert_agent_game_build_held(&mut rt);
        return;
    }

    let mut steps = 0u32;

    let genre = rt
        .call(
            "genre_pack",
            json!({ "genre": "action", "kit_version": "1" }),
        )
        .expect("genre_pack");
    steps += 1;
    assert_eq!(genre["ok"], true);
    assert_eq!(genre["aaa_easy"], true);

    let latch = rt
        .call(
            "assist_latch",
            json!({
                "genre": "action",
                "title": "Neon Yard",
                "scope": "vertical_slice",
            }),
        )
        .expect("assist_latch");
    steps += 1;
    assert_eq!(latch["ok"], true);
    let assist_hash = latch["assist_hash"].as_str().expect("assist_hash").to_string();
    let stage_digests: Vec<String> = latch["stages"]
        .as_array()
        .expect("stages")
        .iter()
        .map(|s| format!("d:{}", s.as_str().unwrap_or("x")))
        .collect();
    assert_eq!(stage_digests.len(), 6);

    let apply = rt
        .call(
            "assist_apply",
            json!({
                "assist_hash": assist_hash,
                "stage_digests": stage_digests,
            }),
        )
        .expect("assist_apply");
    steps += 1;
    assert_eq!(apply["ok"], true);
    assert_eq!(apply["stage_count"], 6);

    let weave = rt
        .call(
            "content_weave",
            json!({
                "title": "Neon Yard",
                "channels": ["art", "audio", "vfx", "ui"],
            }),
        )
        .expect("content_weave");
    steps += 1;
    assert_eq!(weave["ok"], true);
    assert_eq!(weave["aaa_easy"], true);

    let gate = rt
        .call(
            "slice_gate",
            json!({
                "title": "Neon Yard",
                "goal_ok": true,
                "critic_ok": true,
                "digest_budget": 4096,
            }),
        )
        .expect("slice_gate");
    steps += 1;
    assert_eq!(gate["ok"], true);
    assert_eq!(gate["accepted"], true);

    let cook_hash = apply["apply_hash"]
        .as_str()
        .unwrap_or("cook_fixture")
        .to_string();
    let ship = rt
        .call(
            "ship_artifact",
            json!({
                "target": "web",
                "cook_hash": cook_hash,
                "version": "0.1.0",
            }),
        )
        .expect("ship_artifact");
    steps += 1;
    assert_eq!(ship["ok"], true);
    assert!(ship["artifact_hash"].as_str().unwrap().len() >= 8);

    assert!(
        steps <= 6,
        "aaa_slice_steps must be ≤6 outer calls, got {steps}"
    );
    assert_eq!(steps, 6, "fixture path is exactly 6 sealed steps");
    assert_agent_game_build_held(&mut rt);

    let cat = rt.call("list_catalog", json!({})).unwrap();
    assert!(cat["loses_at"].as_array().unwrap().is_empty());
}
