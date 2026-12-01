//! Smoke host: SoA step + native tool dispatch + render stub.

use aether_agent::{observe_schema_json, ToolRuntime, PROTOCOL};
use aether_core::SoaStore;
use aether_render::RenderStub;
use glam::Vec3;
use serde_json::json;

fn main() {
    println!("protocol={PROTOCOL}");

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

    let mut render = RenderStub::new(1280, 720);
    println!("render_gpu={}", render.frame());
}
