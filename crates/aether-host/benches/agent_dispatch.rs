//! Agent round-trip through the REAL host dispatch path.
//!
//! Every call goes through `NativeAgentSession::call_tool` -> `McpDispatcher::dispatch`
//! (strict JSON-schema validation) -> `call_validated` (scene sync, world tools, editor
//! tracking), i.e. the same entry the editor and the MCP session use. This is NOT the
//! in-memory `ToolRuntime` of `aether-agent`'s `tool_dispatch` bench.
//!
//! No GPU is needed: the session is opened with no graphics backend, so the renderer is the
//! CPU stub. Output is one JSON object. Competitor round-trip numbers are estimates.

use aether_core::bench_support::{
    comparisons_json, engine_comparisons, percentile_sorted, Direction, ReferenceSet,
};
use aether_host::app::{AppConfig, NativeAgentSession};
use serde_json::{json, Value};
use std::time::Instant;

fn sample(
    session: &mut NativeAgentSession,
    tool: &str,
    args: &Value,
    n: usize,
) -> Result<Vec<f64>, String> {
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let t0 = Instant::now();
        session.call_tool(tool, args.clone())?;
        out.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    out.sort_by(f64::total_cmp);
    Ok(out)
}

fn summary(sorted: &[f64]) -> Value {
    let r = |v: f64| (v * 1_000_000.0).round() / 1_000_000.0;
    json!({
        "samples": sorted.len(),
        "p50_ms": r(percentile_sorted(sorted, 50.0)),
        "p95_ms": r(percentile_sorted(sorted, 95.0)),
        "p99_ms": r(percentile_sorted(sorted, 99.0)),
        "max_ms": r(sorted.last().copied().unwrap_or(0.0)),
    })
}

fn run() -> Result<Value, String> {
    let mut session = NativeAgentSession::open(AppConfig {
        width: 320,
        height: 180,
        backend: wgpu::Backends::empty(),
        ray_traced_shadows: false,
        taa: false,
    })?;
    session.call_tool("clear", json!({}))?;
    for i in 0..8 {
        session.call_tool(
            "spawn",
            json!({ "kind": "orb", "x": i as f64 * 0.5, "z": 0.0 }),
        )?;
    }

    let n: usize = std::env::var("AETHER_BENCH_SAMPLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300);
    // Warm-up, not recorded.
    for _ in 0..30 {
        session.call_tool("world_hash", json!({}))?;
        session.call_tool("observe", json!({ "digest": true, "limit": 8 }))?;
    }

    let list = sample(&mut session, "native_list_tools", &json!({}), n)?;
    let observe = sample(
        &mut session,
        "observe",
        &json!({ "digest": true, "limit": 8 }),
        n,
    )?;
    let hash = sample(&mut session, "world_hash", &json!({}), n)?;

    // A schema rejection is also a dispatch outcome: confirm the validator is in the path.
    let rejected = session
        .call_tool("spawn", json!({ "kind": "orb", "bogus_field": 1 }))
        .is_err();

    let refs = ReferenceSet::load_workspace(env!("CARGO_MANIFEST_DIR"), "engines.json")?;
    let observe_p50 = percentile_sorted(&observe, 50.0);
    let cmp = comparisons_json(&engine_comparisons(
        &refs,
        "agent_rtt_ms",
        observe_p50,
        Direction::LowerIsBetter,
    )?);

    Ok(json!({
        "bench": "aether-host/agent_dispatch",
        "dispatch_path": "NativeAgentSession::call_tool -> McpDispatcher::dispatch -> call_validated",
        "renderer": "stub (no GPU)",
        "native_list_tools": summary(&list),
        "observe_digest": summary(&observe),
        "world_hash": summary(&hash),
        "schema_validation_rejects_unknown_field": rejected,
        "agent_rtt_vs_competitor_estimates": cmp,
        "pass": rejected,
        "note": "Real host dispatch with schema validation, scene sync and undo tracking. Competitor RTT numbers are estimates (measured-vs-estimate) and cover different work."
    }))
}

fn main() {
    match run() {
        Ok(v) => {
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            if v["pass"] != json!(true) {
                std::process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("agent_dispatch: {e}");
            std::process::exit(1);
        }
    }
}
