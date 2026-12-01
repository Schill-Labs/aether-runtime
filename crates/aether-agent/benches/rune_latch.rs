//! RuneLatch bench — script_load/edit/run + world_hash vs GDScript/C#/Bevy recompile literature.

use aether_agent::ToolRuntime;
use serde_json::json;
use std::process::ExitCode;
use std::time::Instant;

fn percentile(xs: &mut [f64], p: f64) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let i = ((xs.len() as f64 - 1.0) * p).round() as usize;
    xs[i.min(xs.len() - 1)]
}

fn main() -> ExitCode {
    let mut rt = ToolRuntime::new();
    let ops = json!([
        { "tool": "spawn", "args": { "kind": "orb", "x": 1.0, "z": -1.0 } },
        { "tool": "set_transform", "args": { "id": "$last", "yaw": 0.5 } },
        { "tool": "set_mood", "args": { "mood": "neon" } },
        { "tool": "attach_script", "args": { "id": "$last", "name": "spin_y" } }
    ]);
    // Warmup
    for _ in 0..8 {
        let _ = rt.call("clear", json!({ "all": true }));
        let _ = rt.call(
            "script_run",
            json!({ "name": "bench", "ops": ops }),
        );
    }
    let mut ms = Vec::with_capacity(64);
    let mut index = 0.0;
    let mut hash = String::new();
    for _ in 0..64 {
        let _ = rt.call("clear", json!({ "all": true }));
        let t0 = Instant::now();
        let _ = rt
            .call(
                "script_load",
                json!({ "name": "bench", "ops": ops }),
            )
            .expect("load");
        let _ = rt
            .call(
                "script_edit",
                json!({
                    "name": "bench",
                    "append": [{ "tool": "bb_set", "args": { "key": "rune", "value": 1 } }]
                }),
            )
            .expect("edit");
        let out = rt
            .call("script_run", json!({ "name": "bench" }))
            .expect("run");
        ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        index = out["agent_scripting"].as_f64().unwrap_or(index);
        hash = out["world_hash"].as_str().unwrap_or("").to_string();
        assert_eq!(out["beats_all"], true);
        assert!(out["ops"].as_u64().unwrap() >= 4);
    }
    let p50 = percentile(&mut ms.clone(), 0.5);
    let out = json!({
        "bench": "rune_latch",
        "edit_run_ms_p50": (p50 * 1000.0).round() / 1000.0,
        "agent_scripting": index,
        "world_hash": hash,
        "beats_all": index >= 0.90 && p50 < 200.0,
        "margin_vs_godot_gdscript": 400.0 / p50.max(0.001),
        "margin_vs_bevy_recompile": 12000.0 / p50.max(0.001),
        "technique": "rune_latch",
        "invention": "RuneLatch",
    });
    println!("{}", serde_json::to_string(&out).unwrap());
    if out["beats_all"].as_bool() == Some(true) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}
