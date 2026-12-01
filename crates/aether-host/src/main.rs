//! Smoke host: SoA step + native tool dispatch + wgpu/stub render.

use aether_agent::{observe_schema_json, ToolRuntime, PROTOCOL};
use aether_core::SoaStore;
use aether_render::{ClearColor, Renderer};
use glam::Vec3;
use serde_json::json;

fn main() {
    println!("protocol={PROTOCOL}");
    println!("msrv_hint=rustc>=1.87 (wgpu)");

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

    let mut render = pollster::block_on(Renderer::open(1280, 720, false));
    render.set_clear(ClearColor::NEON);
    let stats = render.frame_stats();
    println!(
        "render backend={:?} gpu={} size={}x{}",
        stats.backend, stats.gpu, stats.width, stats.height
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
}
