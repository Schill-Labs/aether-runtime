# Matched browser PBR benchmark

This workload compares Aether's WebGL 2 renderer and glTF loader with PlayCanvas Engine 2.24.3 on the same browser and adapter. It measures direct-light rendering in isolation. Full game loops, asset loading, startup time, post-processing, shadows, and platform export have separate workloads. [PlayCanvas release](https://github.com/playcanvas/engine/releases/tag/v2.24.3) · [Rendering benchmark plan](rendering-benchmarks.md)

## Fixture and controls

The harness generates one redistributable glTF fixture containing 100 procedurally placed boxes and spheres, a floor, four metal/roughness swatches, and one white directional light. Both engines import the same bytes. The PlayCanvas adapter enables the imported light component, which its glTF importer creates disabled. Both use the same camera orbit, clipping planes, vertical field of view, 1280×720 buffer, and device scale factor of one. The output uses sRGB and linear tone mapping with a black background, with antialiasing, IBL, shadows, and post-processing disabled.

The runner accepts results only when the engines use the same hardware adapter and WebGL context attributes. Three fixed camera captures per run must contain lit pixels and match in draw and triangle counts. Color and lighting differences are rendered output and remain visible in the PNGs.

## Run

From the repo root, install the locked dependencies and the pinned comparison engine.

```sh
npm ci
npm install --no-save --package-lock=false --ignore-scripts playcanvas@2.24.3
node scripts/bench-matched-browser/run.mjs ./bench-output/matched-browser --headed
```

Use `--build-only` to build the benchmark and generate the fixture without opening Chrome. Use an empty output directory for each hardware run. Close competing GPU workloads and record display, power, and other relevant run conditions in `AETHER_BENCH_RUN_NOTE`.

Each engine runs 30 warmup frames and 180 sampled frames in three fresh browser contexts. The paired order alternates. The report separates requestAnimationFrame cadence, CPU time submitting render work, and elapsed GPU queries. It preserves individual samples and summarizes the pooled p50, p95 and p99. GPU summary metrics require complete, non-disjoint timer samples for all repetitions. Captures and their pixel checks run outside the timed samples.

The output contains `report.json`, the generated glTF, the exact production bundles, and 18 lossless PNG captures. The report records the revision, fixture and bundle hashes, adapter and driver, browser, render options, raw timings, and capture hashes. Interpret these as fixture-specific observations. A renderer ranking needs broader scenes and equivalent quality targets.

## December 1, 2026 hardware run

The run used headed Chrome 158.0.8127.37 on Windows build 26200, a Ryzen 7 9800X3D, and a Radeon RX 7900 XTX with AMD driver 32.0.32029.2010. Both engines used WebGL 2 through ANGLE Direct3D 11. Windows used the High performance plan. Aether used Three r187 and the peer used PlayCanvas 2.24.3.

| Elapsed milliseconds, 540 samples per engine | Aether p50 / p95 / p99 | PlayCanvas p50 / p95 / p99 |
| --- | --- | --- |
| Browser callback interval | 2.000 / 2.100 / 2.200 | 2.000 / 2.100 / 2.200 |
| CPU render submission | 0.200 / 0.300 / 0.400 | 0.200 / 0.300 / 0.500 |
| GPU time query | 0.106 / 2.041 / 2.140 | 0.115 / 2.218 / 2.505 |

All runs completed their GPU queries. Every sampled capture recorded 101 draws and 36,602 triangles in both engines, and each engine's captures were byte-identical across repeats. Nonblack silhouettes aligned at the three camera positions. Their rendered colors differed by about 18–20 out of 255 per channel on average over the full frame. Per-run GPU medians ranged from 0.020 to 0.116 ms for Aether and from 0.025 to 0.294 ms for PlayCanvas. Those ranges and the shading differences warrant a quality-matched run and more repeats before ranking throughput.

Evidence report SHA-256 `6ea93dca0e7fa95d8feaf77a47c209b3180af5c3c272e711b41043539f96c7a2`. Fixture SHA-256 `e179e7ad8d56a8d806b95f4b610b48ca3f154553ecd04acdeff51c0490f2093a`. Harness revision `4f08a7fb1212418dd38fc60c617c83d2dcc194a7`.
