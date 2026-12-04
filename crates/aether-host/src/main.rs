//! Native Aether host: smoke runner + live AI control plane (`--agent-stdio` / `--agent-http`).

use aether_agent::{observe_schema_json, ToolRuntime, PROTOCOL};
use aether_core::SoaStore;
use aether_host::app::{
    serve_http_boxed, serve_mcp_boxed, serve_stdio_boxed, AppConfig, NativeAgentSession,
};
use aether_host::studio::StudioScene;
use aether_render::{
    demo_intent_grid, ClearColor, IntentWeaver, Renderer, WeaveConfig,
};
use glam::Vec3;
use serde_json::json;

fn maybe_run_agent_mode() -> Option<Result<(), String>> {
    let mut args = std::env::args().skip(1).peekable();
    args.peek()?;
    let mut stdio = false;
    let mut mcp = false;
    let mut studio = false;
    let mut smoke_test = false;
    let mut trigger_crash_test = false;
    let mut http_addr: Option<String> = None;
    let mut http_count: u8 = 0;
    let mut config = AppConfig::default();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--agent-stdio" => stdio = true,
            "--mcp" => mcp = true,
            "--studio" => studio = true,
            "--smoke-test" => smoke_test = true,
            "--trigger-crash-test" => trigger_crash_test = true,
            "--agent-http" | "--http" => {
                let Some(addr) = args.next() else {
                    return Some(Err(format!("{flag} requires a host:port address")));
                };
                http_addr = Some(addr);
                http_count = http_count.saturating_add(1);
            }
            "--vulkan" => config.backend = wgpu::Backends::VULKAN,
            "--dx12" => config.backend = wgpu::Backends::DX12,
            "--metal" => config.backend = wgpu::Backends::METAL,
            "--taa" => config.taa = true,
            "--no-taa" => config.taa = false,
            "--ray-shadows" => config.ray_traced_shadows = true,
            "--width" => {
                let Some(val) = args.next().and_then(|v| v.parse::<u32>().ok()) else {
                    return Some(Err("--width requires a positive integer".into()));
                };
                config.width = val.max(1);
            }
            "--height" => {
                let Some(val) = args.next().and_then(|v| v.parse::<u32>().ok()) else {
                    return Some(Err("--height requires a positive integer".into()));
                };
                config.height = val.max(1);
            }
            other => {
                return Some(Err(format!(
                    "unknown flag '{other}'; usage: aether-host [--mcp | --agent-stdio | --agent-http HOST:PORT | --http HOST:PORT | --studio | --trigger-crash-test] [--smoke-test] [--vulkan | --dx12 | --metal] [--taa | --no-taa] [--ray-shadows] [--width W] [--height H]"
                )));
            }
        }
    }
    let modes = u8::from(stdio) + u8::from(mcp) + u8::from(studio) + http_count;
    if trigger_crash_test {
        if modes > 0 {
            return Some(Err(
                "cannot combine --trigger-crash-test with --mcp, --agent-stdio, --agent-http/--http, or --studio"
                    .into(),
            ));
        }
        return Some(
            aether_host::crash_capture::trigger_crash_test(None, false).map(|val| {
                println!("{val}");
            }),
        );
    }
    if modes > 1 {
        return Some(Err(
            "error: choose one of --mcp, --agent-stdio, --agent-http/--http, or --studio".into(),
        ));
    }
    if modes == 0 {
        return Some(Err(
            "error: specify --mcp, --agent-stdio, --agent-http HOST:PORT, --http HOST:PORT, or --studio"
                .into(),
        ));
    }
    let result = std::thread::Builder::new()
        .name("aether-host-main".to_string())
        .stack_size(16 * 1024 * 1024)
        .spawn(move || -> Result<(), String> {
            let mut session = NativeAgentSession::open_boxed(config)?;
            if studio {
                if StudioScene::default_asset_root()
                    .is_ok_and(|p| p.join("scenes/photoreal_studio.json").is_file())
                {
                    let _ =
                        session.call_tool("native_render_config", json!({ "studio_mode": true }));
                }
                if smoke_test {
                    println!(
                        "{}",
                        json!({
                            "ok": true,
                            "mode": "studio",
                            "smoke_test": true,
                            "protocol": PROTOCOL,
                        })
                    );
                    return Ok(());
                }
                return serve_http_boxed(session, "127.0.0.1:0");
            }
            if mcp {
                serve_mcp_boxed(session)
            } else if stdio {
                serve_stdio_boxed(session)
            } else {
                serve_http_boxed(session, &http_addr.unwrap())
            }
        })
        .map_err(|e| format!("failed to spawn host worker thread: {e}"))
        .and_then(|handle| {
            handle
                .join()
                .unwrap_or_else(|_| Err("host worker thread terminated unexpectedly".to_string()))
        });
    Some(result)
}

fn main() {
    if aether_host::crash_capture::init()
        == aether_host::crash_capture::InitOutcome::CrashReporterChildExit
    {
        return;
    }
    if let Some(result) = maybe_run_agent_mode() {
        if let Err(err) = result {
            eprintln!("aether-host error: {err}");
            std::process::exit(1);
        }
        return;
    }
    println!("protocol={PROTOCOL}");
    println!("msrv_hint=rustc>=1.90 (wgpu)");

    let mut store = SoaStore::new();
    for i in 0..64 {
        store
            .alloc(
                i,
                Vec3::new((i as f32) * 0.5, 2.0, (i as f32) * 0.3),
                0.5,
                1.0,
            )
            .expect("alloc");
    }
    let checks = store.step(1.0 / 60.0, -18.0, 0.35, 0.12, 2.5);
    println!("soa bodies={} checks={checks}", store.count());

    let mut rt = ToolRuntime::new();
    let _ = rt.call("undo_checkpoint", json!({ "label": "boot" }));
    let _ = rt.call(
        "spawn",
        json!({ "kind": "monolith", "x": 0.0, "y": 0.0, "z": 0.0 }),
    );
    let obs = rt
        .call("observe", json!({ "compact": true }))
        .expect("observe");
    let hash = rt.call("world_hash", json!({})).expect("hash");
    println!(
        "tools n={} hash={} observe_bytes={}",
        obs["n"],
        hash["hash"],
        obs.to_string().len()
    );

    let schema = observe_schema_json();
    println!("observe_schema_bytes={}", schema.len());

    let mut render = pollster::block_on(Renderer::open(640, 360, false));
    render.set_clear(ClearColor::NEON);
    render.set_instances(&aether_render::neon_grid(256));
    let stats = render.frame_stats();
    println!(
        "render backend={:?} gpu={} instances={} tris={} size={}x{} ({})",
        stats.backend,
        stats.gpu,
        stats.instances,
        stats.triangles,
        stats.width,
        stats.height,
        aether_render::Renderer::adapter_info_hint()
    );
    if stats.gpu {
        let px = pollster::block_on(render.capture_rgba()).expect("capture");
        println!(
            "render capture_bytes={} px0=[{},{},{},{}]",
            px.len(),
            px[0],
            px[1],
            px[2],
            px[3]
        );
    }

    // Intent Weave — authored-motion presents (not DLSS/FSR FG).
    let _ = rt.call(
        "set_weave",
        json!({ "enabled": true, "latch_hz": 30, "present_hz": 120 }),
    );
    let mut weave = IntentWeaver::new(WeaveConfig {
        latch_w: 320,
        latch_h: 180,
        present_w: 640,
        present_h: 360,
        latch_hz: 30.0,
        present_hz: 120.0,
    });
    weave.latch_synthetic_neon();
    weave.set_intents(&demo_intent_grid(8, 5, 0.04));
    let ws = weave.bench_presents(12);
    println!(
        "intent_weave add_latency_ms={:.3} present_fps={:.1} ratio={:.1} samples={} (not optical-flow FG)",
        ws.add_latency_ms, ws.present_fps, ws.weave_ratio, ws.intent_samples
    );
    let weave_tool = rt.call("weave_stats", json!({})).expect("weave_stats");
    println!(
        "weave_stats tool latch_hz={} present_hz={}",
        weave_tool["latch_hz"], weave_tool["present_hz"]
    );

    // HostConnect — Claude/Codex/Cursor bridge (not Hub AI plugins).
    let hc = rt
        .call(
            "host_connect",
            json!({ "op": "seal", "id": "smoke", "host": "claude", "mode": "both" }),
        )
        .expect("host_connect seal");
    let schemas = rt
        .call(
            "host_connect",
            json!({ "op": "schemas", "host": "cursor", "mode": "mcp" }),
        )
        .expect("host_connect schemas");
    let invoked = rt
        .call(
            "host_connect",
            json!({
                "op": "invoke",
                "host": "codex",
                "call": {
                    "id": "call_smoke",
                    "type": "function",
                    "function": { "name": "ping", "arguments": "{}" }
                }
            }),
        )
        .expect("host_connect invoke");
    println!(
        "host_connect hash={} cursor_tools={} invoke_ok={}",
        hc["host_connect_hash"],
        schemas["tool_count"],
        invoked["ok"]
    );
}
