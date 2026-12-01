# Matched Godot Vulkan fixture

Godot 4.7.2 Forward+ loads the exact glTF bytes from the [qualified browser benchmark](matched-browser-benchmark.md) and uses its camera positions at 1280×720. The harness checks the fixture and reference PNG hashes before loading. It uses the official Windows x64 build with the console executable. The published archive SHA-256 is `731980f9608d61333e5baf54a2ef17210acc7a538446c0cb9969f002aca1e953`. [Godot 4.7.2 archive](https://godotengine.org/download/archive/4.7.2-stable/) · [Release assets](https://github.com/godotengine/godot-builds/releases/tag/4.7.2-stable)

The fixture uses Godot's native Lambert diffuse path with dielectric glTF materials and specular disabled. The environment is black with linear tone mapping and ambient lighting disabled. MSAA, screen-space AA, TAA, shadows, and resolution scaling are disabled. Godot's non-physical directional light path multiplies energy by π before the Lambert shader divides by π. The adapter therefore sets the light energy from the authored intensity divided by π. The original glTF direction and colors are preserved. [Godot light storage](https://github.com/godotengine/godot/blob/4.7.2-stable/servers/rendering/renderer_rd/storage_rd/light_storage.cpp) · [Forward+ lighting shader](https://github.com/godotengine/godot/blob/4.7.2-stable/servers/rendering/renderer_rd/shaders/scene_forward_lights_inc.glsl)

## Reproduce

```sh
npm ci
node scripts/bench-matched-godot/run.mjs <Godot-console.exe> <qualified-browser-output> <Godot-output>
```

Use `--inspect-only` to validate the fixture on the dummy rendering driver or `--quality-only` to capture the three Vulkan views without timing. The runner uses the browser quality thresholds and retains PNGs, raw RGBA, command logs, and JSON samples in the output directory. Timing begins after all three captures pass. Each of three fresh Godot processes warms up for 60 frames and collects 240 samples. VSync is disabled.

## December 1, 2026 hardware run

Godot 4.7.2 official `ed1daf0bf` ran on Windows build 26200, an RX 7900 XTX, AMD driver 32.0.32029.2010 and Vulkan 1.4.359. The Windows High performance plan was active. Godot reported 14 draws and 36,602 visible primitives in each capture.

| Camera frame | Foreground RGB MAE out of 255 | Foreground p95 channel error | Lit mask disagreement |
| --- | --- | --- | --- |
| 0 | 0.008239 | 0 | 1 pixel |
| 60 | 0.008032 | 0 | 0 pixels |
| 180 | 0.007587 | 0 | 0 pixels |

| Godot elapsed milliseconds, 720 samples | p50 | p95 | p99 |
| --- | --- | --- | --- |
| Vulkan viewport GPU time | 0.038 | 0.049 | 0.079 |
| Viewport render CPU time | 0.053 | 0.126 | 0.279 |
| Draw interval | 0.595 | 2.505 | 3.723 |

Per-run GPU medians were 0.039, 0.038, and 0.038 ms. The Godot viewport instrumentation and browser WebGL timer queries cover different submission boundaries. The captures establish a common image workload. Use each timing result for its reported API and instrumentation. [Godot RenderingServer viewport timings](https://docs.godotengine.org/en/4.7/classes/class_renderingserver.html#class-renderingserver-method-viewport-get-measured-render-time-gpu)

Native report SHA-256 `84a6b2b31900a4cabd53a1d982916972e127f360f205120d42bac40df62f05c6`. Browser reference report SHA-256 `e0dff71321f58b11e1b572ba1da9bffdb4b7cd90df2b2e5cba80d171dc0a0fdc`. Harness revision `6881806cc4c7bba16a4a8677cd43f98d6d59d1b2`.
