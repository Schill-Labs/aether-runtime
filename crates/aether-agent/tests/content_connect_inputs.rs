use aether_agent::ToolRuntime;
use serde_json::json;

#[test]
fn raw_connector_sources_require_conversion_before_latching() {
    for (format, uri) in [
        ("fbx", "file:///models/marker.fbx"),
        ("usd", "file:///models/marker.usda"),
        ("obj", "file:///models/marker.obj"),
    ] {
        let mut runtime = ToolRuntime::new();
        let connect = format!("{format}_connect");
        let export = format!("{format}_export");

        let seal = runtime
            .call(&connect, json!({"op":"seal","id":"marker","source":format}))
            .unwrap();
        assert_eq!(seal["source"], format);

        let fixture = runtime
            .call(&export, json!({"source":"stub://marker"}))
            .unwrap();
        assert_eq!(
            fixture["gltf_url"],
            format!("stub://{format}_connect/marker.gltf")
        );
        assert_eq!(fixture["fixture"], true);

        let before = runtime.call("world_hash", json!({})).unwrap();
        for (tool, args) in [
            (&export, json!({"source":uri})),
            (&connect, json!({"op":"invoke","source":uri})),
        ] {
            assert!(runtime
                .call(tool, args)
                .unwrap_err()
                .contains("external converter"));
            assert_eq!(runtime.call("world_hash", json!({})).unwrap(), before);
        }
    }
}
