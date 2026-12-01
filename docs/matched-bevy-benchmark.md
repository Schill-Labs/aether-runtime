# Matched Bevy Vulkan fixture

This harness uses Bevy 0.20.1 with its native glTF importer and Forward PBR pipeline. It verifies the qualified browser report, glTF bytes, and reference PNG hashes before rendering. The shared camera positions and 1280ÃƒÆ’Ã¢â‚¬â€720 resolution come from the [calibrated browser fixture](matched-browser-benchmark.md). It uses black clear color, disabled ambient lighting, no tone compression, one directional light, and disabled MSAA and shadows. The camera cancels Bevy's native exposure normalization and glTF dielectric material specularity is set to zero. Bevy's native Burley diffuse path remains active. [Bevy 0.20.1 release](https://github.com/bevyengine/bevy/releases/tag/v0.20.1) Ãƒâ€šÃ‚Â· [Bevy direct-light shader](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_pbr/src/render/pbr_lighting.wesl)

## Reproduce

```sh
npm.cmd ci --omit=dev
cargo +1.99.1 build --release --locked --manifest-path scripts/bench-matched-bevy/Cargo.toml
node scripts/bench-matched-bevy/run.mjs <Bevy-executable> <qualified-browser-output> <Bevy-output>
```

Use `--quality-only` to verify the captures before scheduling timing. The harness retains both raw RGBA images, native screenshots, JSON measurements, and process logs. Warmup starts after Bevy reports nonzero primitives in the native opaque pass. Timing runs only after all three native images qualify under the browser thresholds. Bevy's renderer diagnostics label the main opaque 3D pass. These GPU and CPU measurements cover that pass's intervals. The browser and Godot have their own timing boundaries. [Bevy render diagnostics](https://docs.rs/bevy/0.20.1/bevy/render/diagnostic/struct.RenderDiagnosticsPlugin.html)

## MikeTest qualification on December 1, 2026

Bevy 0.20.1 ran on Windows 11 build 26300 with an NVIDIA GeForce RTX 5060 Ti and driver 596.49, using Vulkan in the active desktop session. All three native captures passed the same foreground gate against the calibrated Aether browser reference.

| Camera frame | Foreground RGB MAE out of 255 | Foreground p95 channel error | Lit mask disagreement |
| --- | --- | --- | --- |
| 0 | 1.0694 | 4 | 2 pixels |
| 60 | 1.0611 | 4 | 4 pixels |
| 180 | 1.0337 | 4 | 3 pixels |

The initial preflight captured before the opaque geometry pipeline had rendered and returned black images. Its evidence was retained separately. The later preflight counted warmup after a nonzero primitive result and captured the lit scene.

Qualified report SHA-256 `a6113beb57f652bc13caa31b6ebab9a217b75d423af6e573c2b2a8d3b2c622da`. Initial rejected report SHA-256 `ee07786e97fad2e4c85b665f562a139b4748d7d69938247091164df097a70628`. Qualified harness revision `f79b75ca74a54e83f46039c26fbdaa2678bbe87b`.

## MikeTest timing

The timed run repeated all three quality captures and matched their qualification PNG hashes. It then collected 240 samples in each of three fresh Vulkan processes. Each process counted 60 warmup frames after the opaque primitive counter became nonzero.

| Bevy main opaque 3D pass milliseconds, 720 samples | p50 | p95 | p99 |
| --- | --- | --- | --- |
| GPU time | 0.027648 | 0.028672 | 0.028672 |
| Render CPU time | 0.0061 | 0.0088 | 0.0108 |

These timings cover the native Bevy opaque pass on the RTX 5060 Ti. The browser reference was captured on the RX 7900 XTX. The browser, Godot, and Bevy timers also cover distinct scopes.

Final report SHA-256 `308377ab89e63ca19b4e1fae98e1d6e53d920899f777eee01773a0904e831c11`. Harness revision `93dfac3052d64bfdf66aa52ee06178fffef12355`.
