# Matched browser PBR benchmark

This workload compares Aether's WebGL 2 renderer and glTF loader with PlayCanvas Engine 2.24.3 on the same browser and adapter. The controlled lane measures direct diffuse lighting. Full game loops, asset loading, startup, post-processing, shadows, and platform export have separate workloads. [PlayCanvas release](https://github.com/playcanvas/engine/releases/tag/v2.24.3) · [Rendering benchmark plan](rendering-benchmarks.md)

## Fixture and calibration

The generated glTF contains 100 procedurally placed boxes and spheres, a floor, four dielectric color swatches, and one white directional light. Both engines import the same bytes with metalness and `KHR_materials_specular` weight set to zero. The camera orbit, clipping planes, vertical field of view, 1280×720 buffer, and device scale factor of one match. The output uses sRGB and linear tone mapping with a black background. Antialiasing, IBL, shadows, and post-processing are disabled.

PlayCanvas enables the imported light component and receives an intensity conversion in the benchmark adapter. Three's Lambert diffuse multiplies by `1/π`, and PlayCanvas accumulates direct diffuse without that factor. The adapter converts the common glTF intensity of `1.7` to `1.7/π` in PlayCanvas's linear-light convention. Its public intensity parameter applies a power of `2.2` to settings below one, so the adapter supplies the inverse encoding. Both engines retain their built-in draw and material paths. [Three r187 Lambert shader](https://github.com/mrdoob/three.js/blob/r187/src/renderers/shaders/ShaderChunk/common.glsl.js) · [PlayCanvas direct lighting shader](https://github.com/playcanvas/engine/blob/v2.24.3/src/scene/shader-lib/glsl/chunks/lit/frag/lighting/lightFunctionLight.js) · [PlayCanvas light implementation](https://github.com/playcanvas/engine/blob/v2.24.3/src/scene/light.js)

Before timing, three fixed camera captures must match in hardware adapter, WebGL context options, draw count, and triangle count. Image gates use the union of pixels above level 1 in any RGB channel. The lit union must cover at least 10% of the frame, and the fractional mask disagreement is limited to 0.002. The foreground mean absolute RGB error must be at most 2 of 255 levels, with p95 channel error at most 4. The report also records the full-frame error and the foreground crop. Every timed repeat must reproduce the qualified PNGs byte-for-byte.

## Run

From the repo root, install the locked dependencies and the pinned comparison engine.

```sh
npm ci
npm install --no-save --package-lock=false --ignore-scripts playcanvas@2.24.3
node --test scripts/bench-matched-browser/quality.test.mjs
node scripts/bench-matched-browser/run.mjs ./bench-output/matched-browser --headed
```

Use `--build-only` to generate the fixture without opening Chrome, or `--quality-only` to run and archive capture checks. Use an empty output directory for each run. Close competing GPU workloads and record display and power conditions in `AETHER_BENCH_RUN_NOTE`.

Each engine runs 60 warmup frames and 240 sampled frames in six fresh browser contexts. The pair order alternates evenly. Raw requestAnimationFrame intervals, CPU render submission, and GPU query times are separate. GPU summaries require complete, non-disjoint samples for all repetitions. Inspect pooled percentiles alongside the per-run GPU percentiles. Captures and pixel checks run outside the timed samples.

The output contains `report.json`, the glTF, the hashed production bundles, six quality-preflight PNGs, and 36 timed-repeat PNGs. These measurements support a comparison for this diffuse fixture. Reflective materials, post-processing, and more complex visibility workloads need their own gates and hardware repeats.

## December 1, 2026 calibrated hardware run

Headed Chrome 158.0.8127.37 ran on Windows build 26200, a Ryzen 7 9800X3D, and a Radeon RX 7900 XTX with AMD driver 32.0.32029.2010. Both engines used ANGLE Direct3D 11 and the Windows High performance plan. Aether used Three r187 and the peer used PlayCanvas 2.24.3.

All three views passed. Both engines drew 101 calls and 36,602 triangles per capture. The lit masks matched exactly, and the foreground mean RGB error ranged from 0.000385 to 0.000446 across 255 channel levels. Each view had at least 99.965% byte-identical RGB pixels and zero p95 foreground channel error. A few pixel differences reached 60 levels. All 36 timed-repeat captures matched their corresponding engine's preflight PNG hashes.

| Elapsed milliseconds, 1,440 samples per engine | Aether p50 / p95 / p99 | PlayCanvas p50 / p95 / p99 |
| --- | --- | --- |
| Browser callback interval | 2.000 / 4.000 / 6.000 | 2.000 / 4.000 / 4.400 |
| CPU render submission | 0.200 / 0.400 / 0.600 | 0.200 / 0.400 / 0.500 |
| GPU time query | 0.01260 / 2.75740 / 4.12018 | 0.01424 / 2.73540 / 3.95572 |

All GPU timer samples completed. Aether's per-run GPU medians ranged from 0.01244 to 0.01272 ms, and PlayCanvas's ranged from 0.01408 to 0.01432 ms. Tail results varied across repeats. These are observations for one diffuse scene at one resolution and hardware configuration.

Evidence report SHA-256 `e0dff71321f58b11e1b572ba1da9bffdb4b7cd90df2b2e5cba80d171dc0a0fdc`. Fixture SHA-256 `e2fdb5a81961de322716124df2dfc917ab187aef61f9461d92c7b2998acfde15`. Harness revision `132ae758f7937bae42682349e087786150e59017`.

## Earlier reflective run

The run used headed Chrome 158.0.8127.37 on Windows build 26200, a Ryzen 7 9800X3D, and a Radeon RX 7900 XTX with AMD driver 32.0.32029.2010. Both engines used WebGL 2 through ANGLE Direct3D 11. Windows used the High performance plan. Aether used Three r187 and the peer used PlayCanvas 2.24.3.

| Elapsed milliseconds, 540 samples per engine | Aether p50 / p95 / p99 | PlayCanvas p50 / p95 / p99 |
| --- | --- | --- |
| Browser callback interval | 2.000 / 2.100 / 2.200 | 2.000 / 2.100 / 2.200 |
| CPU render submission | 0.200 / 0.300 / 0.400 | 0.200 / 0.300 / 0.500 |
| GPU time query | 0.106 / 2.041 / 2.140 | 0.115 / 2.218 / 2.505 |

All runs completed their GPU queries. Every sampled capture recorded 101 draws and 36,602 triangles in both engines, and each engine's captures were byte-identical across repeats. Nonblack silhouettes aligned at the three camera positions. Their rendered colors differed by about 18–20 out of 255 per channel on average over the full frame. Per-run GPU medians ranged from 0.020 to 0.116 ms for Aether and from 0.025 to 0.294 ms for PlayCanvas. Those ranges and the shading differences warrant a quality-matched run and more repeats before ranking throughput.

Evidence report SHA-256 `6ea93dca0e7fa95d8feaf77a47c209b3180af5c3c272e711b41043539f96c7a2`. Fixture SHA-256 `e179e7ad8d56a8d806b95f4b610b48ca3f154553ecd04acdeff51c0490f2093a`. Harness revision `4f08a7fb1212418dd38fc60c617c83d2dcc194a7`.
