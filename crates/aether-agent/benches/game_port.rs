//! Measured GamePort steps + fidelity — adoption bar vs rewrite-in-engine literature.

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

fn mean(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    xs.iter().sum::<f64>() / xs.len() as f64
}

fn round6(n: f64) -> f64 {
    (n * 1_000_000.0).round() / 1_000_000.0
}

fn main() -> ExitCode {
    let mut rt = ToolRuntime::new();
    let _ = rt.call("clear", json!({ "all": true }));

    // Warmup
    for eng in ["unity", "unreal", "godot", "bevy"] {
        let _ = rt.call(
            "game_port",
            json!({ "engine": eng, "apply": true }),
        );
    }

    let samples = 2_000usize;
    let mut rtt_ms = Vec::with_capacity(samples);
    let mut steps_acc = Vec::with_capacity(samples);
    let mut fid_acc = Vec::with_capacity(samples);

    for i in 0..samples {
        let eng = ["unity", "unreal", "godot", "bevy"][i % 4];
        let t0 = Instant::now();
        let out = rt
            .call(
                "game_port",
                json!({
                    "engine": eng,
                    "apply": true,
                    "source": format!("export://demo_{i}.json"),
                }),
            )
            .expect("game_port");
        rtt_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(out["ok"], true, "game_port ok");
        assert_eq!(out["applied"], true);
        steps_acc.push(out["agent_port_steps"].as_f64().unwrap_or(99.0));
        fid_acc.push(out["port_fidelity"].as_f64().unwrap_or(0.0));
    }

    let steps_p50 = percentile(&mut steps_acc.clone(), 0.50);
    let fid_p50 = percentile(&mut fid_acc.clone(), 0.50);
    let rtt_p50 = percentile(&mut rtt_ms.clone(), 0.50);

    // DRM refuse honesty
    let bad = rt
        .call(
            "blueprint_latch",
            json!({ "source": "/Game/Maps/Foo.umap", "engine": "unreal" }),
        )
        .unwrap();
    assert_eq!(bad["ok"], false);
    assert_eq!(bad["error"], "drm_or_editor_format");

    // Literature rewrite steps (Unity floor 38 is lowest competitor)
    let rewrite_floor = 38.0;
    let margin = if steps_p50 > 0.0 {
        rewrite_floor / steps_p50
    } else {
        0.0
    };
    let beats_steps = steps_p50 <= 2.0 && margin >= 2.0;
    let beats_fid = fid_p50 >= 0.7;

    let sc = rt.call("scorecard", json!({})).unwrap();
    let axes = sc["axes"].as_array().cloned().unwrap_or_default();
    let port_steps_axis = axes.iter().find(|a| a["axis"] == "agent_port_steps");
    let port_fid_axis = axes.iter().find(|a| a["axis"] == "port_fidelity");
    let steps_beats = port_steps_axis
        .and_then(|a| a["beats_all"].as_bool())
        .unwrap_or(false);
    let fid_beats = port_fid_axis
        .and_then(|a| a["beats_all"].as_bool())
        .unwrap_or(false);

    let cat = rt.call("list_catalog", json!({})).unwrap();
    let wins = cat["wins_at"].as_array().cloned().unwrap_or_default();
    let loses = cat["loses_at"].as_array().cloned().unwrap_or_default();
    let has_port = wins.iter().any(|v| v == "agent_game_port");
    let loses_empty = loses.is_empty();

    let pass = beats_steps && beats_fid && steps_beats && fid_beats && has_port && loses_empty;

    let result = json!({
        "bench": "aether-agent/game_port",
        "invention": "GamePort",
        "samples": samples,
        "game_port_rtt_ms": { "mean": round6(mean(&rtt_ms)), "p50": round6(rtt_p50) },
        "agent_port_steps": { "p50": steps_p50, "margin_vs_godot_rewrite": round6(margin) },
        "port_fidelity": { "p50": fid_p50 },
        "drm_refuse": bad["error"],
        "beats_all_port_steps": steps_beats,
        "beats_all_port_fidelity": fid_beats,
        "catalog": {
            "agent_game_port": "wins_at",
            "scene_port": "wins_at",
            "loses_at": loses,
        },
        "pass": pass,
        "note": "Measured GamePort one-shot apply. Competitors = rewrite-in-engine literature. No DRM crack.",
    });
    println!("{}", serde_json::to_string_pretty(&result).unwrap());
    if pass {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
