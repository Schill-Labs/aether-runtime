# Matched Bevy Vulkan fixture

This harness uses Bevy 0.20.1 with its native glTF importer and Forward PBR pipeline. It verifies the qualified browser report, glTF bytes, and reference PNG hashes before rendering. The shared camera positions and 1280×720 resolution come from the [calibrated browser fixture](matched-browser-benchmark.md). It uses black clear color, disabled ambient lighting, no tone compression, one directional light, and disabled MSAA and shadows. The camera cancels Bevy's native exposure normalization and glTF dielectric material specularity is set to zero. Bevy's native Burley diffuse path remains active. [Bevy 0.20.1 release](https://github.com/bevyengine/bevy/releases/tag/v0.20.1) · [Bevy direct-light shader](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_pbr/src/render/pbr_lighting.wesl)

## Reproduce

```sh
npm ci --omit=dev
cargo +1.99.1 build --release --locked --manifest-path scripts/bench-matched-bevy/Cargo.toml
node scripts/bench-matched-bevy/run.mjs <Bevy-executable> <qualified-browser-output> <Bevy-output>
```

Use `--quality-only` to verify the captures before scheduling timing. The harness retains both raw RGBA images, native screenshots, JSON measurements, and process logs. Timing runs only after all three native images qualify under the browser thresholds. Bevy's renderer diagnostics label the main opaque 3D pass. These GPU and CPU measurements cover that pass's intervals. The browser and Godot have their own timing boundaries. [Bevy render diagnostics](https://docs.rs/bevy/0.20.1/bevy/render/diagnostic/struct.RenderDiagnosticsPlugin.html)
