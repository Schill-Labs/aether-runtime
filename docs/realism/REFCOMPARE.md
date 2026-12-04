# Reference-Compare Rig (`refcompare`)

The Pillar A reference-compare rig measures Aether's shipped real-time rendering output against an offline reference path tracer (`OfflineReferencePathTracer`) of the same scene and camera, and scores external engine captures (such as Unreal Engine) using the same command and schema.

## Prerequisites

1. **Rust binary** (`aether-refcompare`):
   ```powershell
   $env:CARGO_TARGET_DIR = ".\target"
   $env:CARGO_PROFILE_DEV_DEBUG = "0"
   $env:CARGO_PROFILE_TEST_DEBUG = "0"
   $env:CARGO_INCREMENTAL = "0"
   cargo build -p aether-host --bin aether-refcompare -j 4
   ```
2. **Python environment** (`tools/refcompare/.venv`):
   ```powershell
   python -m venv tools/refcompare/.venv
   .\tools\refcompare\.venv\Scripts\pip.exe install -r tools/refcompare/requirements.txt
   ```
   All 10 direct and transitive dependencies in `tools/refcompare/requirements.txt` are pinned to exact versions (`flip-evaluator==1.7.0`, `numpy==2.4.4`, `scikit-image==0.26.0`, `scipy==1.17.1`, `pillow==12.2.0`, etc.).

## Single-Command Capture & Scoring (`run`)

```powershell
.\tools\refcompare\.venv\Scripts\python.exe tools/refcompare/refcompare.py run `
  --scene public/scenes/photoreal_studio.json `
  --camera hero `
  --spp 256 `
  --second-ref-seed 2 `
  --out-dir evidence/realism/2026-12-04-photoreal_studio
```

Other built-in scene examples:
- Sponza (auto-downloads SHA-256-verified Khronos Sponza CC-BY-4.0 assets into git-ignored `target/sponza-source/`):
  ```powershell
  .\tools\refcompare\.venv\Scripts\python.exe tools/refcompare/refcompare.py run `
    --scene scripts/sponza-preview-scene.json --camera hero --spp 256 --second-ref-seed 2 `
    --out-dir evidence/realism/2026-12-04-sponza
  ```
- Arena (glossy metals/dielectrics + emissive `gold_emit` arch):
  ```powershell
  .\tools\refcompare\.venv\Scripts\python.exe tools/refcompare/refcompare.py run `
    --scene public/scenes/arena.json --camera hero --spp 256 --second-ref-seed 2 `
    --out-dir evidence/realism/2026-12-04-arena
  ```
- Explicit camera override (`--eye X,Y,Z --target X,Y,Z --fov DEG`) or named camera JSON (`--camera-path cameras.json --camera shot_a`) are also supported.

### Shipped Real-Time Configuration & Timing Separation

- `aether-refcompare` captures the shipped real-time renderer configuration (`ssr = true`, `bounce_field = true`, `rt_gi = false`, `rt_shadows = true`, `rt_skylight_samples = 4`, `rt_reflection_samples = 1`, `taa = true`, matching `crates/aether-host/src/app.rs:594-597,2543`) without overriding features unless explicit challenger flags (`--disable-rt-shadows`, `--rt-exposure-override`) are passed.
- Every active renderer setting (`renderer_settings`, populated from `Renderer::reference_renderer_settings()`) is recorded in both `capture_meta.json` and `result.json`.
- Pure GPU frame time (`frame_time_p50_ms`, `frame_time_p95_ms`, `frame_time_mean_ms`) is measured via hardware GPU timestamp queries (`Renderer::profile_gpu_frames`) with zero CPU readback sync; wall-clock frame time including `capture_rgba()` GPU->CPU readback is reported separately (`wall_plus_readback_p50_ms`, `wall_plus_readback_p95_ms`, `wall_plus_readback_mean_ms`).
- `Renderer::set_retain_hdr_panorama_cpu(bool)` defaults to `false` so normal games do not retain an extra CPU copy of HDR panoramas; `aether-refcompare` enables it only when running the reference path tracer.

### Outputs Written Under `evidence/realism/<date>-<scene>/`

1. `realtime.png` — real-time frame after fixed warm-up (`--warmup 24`).
2. `reference.png` — converged `OfflineReferencePathTracer` frame of the same scene and camera (plus `reference_run2.png` when `--second-ref-seed` is provided).
3. `error_heatmap.png` — NVIDIA FLIP magma perceptual error map (`0.0` black = identical, `1.0` bright yellow = maximum perceptual error), plus `comparison_strip.png` (`reference | realtime | error_heatmap`).
4. Temporal-stability metrics in `result.json` — measured on 12 static frames and 16 post-move settle frames after a 10-frame smooth lateral camera excursion and exact pose return. Every temporal frame is SHA-256 hashed (`static_frame_hashes`, `settle_frame_hashes`) before temporary cleanup (pass `--keep-temporal-frames` to retain `temporal/*.png` on disk). `frames_to_settle` uses an absolute convergence threshold (`mean_u8 <= 0.50` and `p99_u8 <= 4.0`) and returns `null` when the renderer does not settle within the window.
5. `result.json` — schema `aether.refcompare/1`, holding FLIP (`mean`, `median`, `q1`, `q3`, `p95`, `p99`, `min`, `max`), SSIM (`luma`, `rgb`), PSNR (`srgb_db`, `linear_db`), RMSE/MAE/luma ratio, temporal stability, 2-run reference Monte Carlo noise, `renderer_settings`, GPU vs wall+readback frame times, `commit`, `git_dirty` / `git_dirty_files` (excluding `evidence/`), exact command, resolution, sample counts, GPU, backend, and SHA-256 checksums of all output images.

## Scoring an External Capture (e.g. Unreal Engine)

An external capture of the same scene and camera (same resolution, sRGB PNG) can be scored against Aether's `reference.png` with the exact same metrics and `result.json` schema:

```powershell
.\tools\refcompare\.venv\Scripts\python.exe tools/refcompare/refcompare.py score `
  --reference evidence/realism/2026-12-04-sponza/reference.png `
  --candidate path/to/unreal_sponza_hero.png `
  --out-dir evidence/realism/2026-12-04-sponza-unreal `
  --metadata path/to/unreal_meta.json
```

Optional `--temporal-dir` accepts a directory containing `static_00.png..` and `settle_00.png..` to compute identical temporal-stability metrics for the external renderer.

## Reference Path Tracer Architecture & Bounded Biases

### Why Existing `PathTracerConfig` ("ReSTIR-PT") Was Rejected

An automated GPU audit (`existing_restir_pt_audit_fails_honest_reference_criteria` in `crates/aether-render/tests/reference_pt_honesty.rs`, marked `#[ignore]` so normal test runs do not assert that legacy code stays broken; run with `--ignored`) verified on the RTX 5060 Ti that the existing `PathTracerConfig` fails the white-furnace test at `mean = 0.95501` (`-4.5%` energy loss), due to single-scattering GGX without multiscattering compensation, `Rgba16Float` running-mean quantization, firefly clamping (`14.0`), and bilateral spatial filtering.

### `OfflineReferencePathTracer` Design and Known Bounded Biases

`crates/aether-render/src/reference_pt.rs` implements a brute-force progressive hardware `wgpu_ray_query` offline reference path tracer with 32-bit float accumulation, Kulla-Conty (2017) 64×64 multiscattering GGX LUT, energy-conserving dielectric-diffuse coupling, 2D CDF HDRI panorama importance sampling + power-heuristic MIS, emissive-triangle MIS, alpha-mask testing, tangent-space normal maps, no denoiser, no temporal reuse, and no firefly clamping.

Because finite-depth hardware path tracing is not strictly zero-bias, every remaining bounded bias is explicitly tracked below:

| Bounded Bias | Implementation Detail | Measured / Bounded Size |
|---|---|---|
| Finite bounce cap (`max_bounces = 8`) | Path terminates after 8 bounces (no Russian roulette infinite tail) | Measured `-0.399%` mean non-emitter luma on Cornell Box (`max_bounces = 8` `0.07062` vs `max_bounces = 16` `0.07090` in `bounce_cap_8_vs_16_bias_measured`). |
| Alpha-cutout traversal loop cap (`64` hits) | `MAX_ALPHA_HITS = 64u` per ray segment for alpha-masked foliage/cutouts | Zero truncation on tested scenes (Sponza foliage depth < 12 layers); paths piercing > 64 consecutive transparent cutouts terminate the segment. |
| Material texture atlas packing (`4096×4096`, `1 px` wrapped gutter) | Textures are downsampled with a linear-aware box filter (`downsample_rgba_box`) into `254..2046 px` content tiles surrounded by a `1 px` wrapped gutter to prevent bilinear cross-tile bleeding; atlas overflow returns `Err(RenderError::...)` instead of silently dropping tiles | Preserves average reflectance and eliminates cross-tile bleed; high-frequency micro-texels above the tile cap are box-filtered. |

### Automated GPU Verification Suite

Run the automated GPU verification suite:

```powershell
$env:AETHER_REQUIRE_GPU = "1"
cargo test -p aether-render --test reference_pt_honesty -j 4 -- --nocapture
```

Measured results on NVIDIA GeForce RTX 5060 Ti (Vulkan, **14/14 non-ignored passed** in 10.05 s, 0 skipped, 0 failed, 1 ignored):
- `white_furnace_diffuse_sphere_uniform_within_1_percent`: PBR dielectric `r = 1.0` `mean = 0.99944`; Pure Lambertian `mean = 0.99973`.
- `white_furnace_panorama_mis_uniform_within_1_percent`: 64×32 uniform HDRI panorama with yaw `27.5°` + MIS: `mean = 0.99918`.
- `non_uniform_panorama_mis_matches_bsdf_only`: 64×32 non-uniform HDRI panorama (`[40, 25, 10]` softbox + yaw `35°`) matched pure CPU `f64` BSDF-only sampling across all 5 sphere probes (`left` `0.8265/0.6125/0.4896` vs `0.8270/0.6126/0.4894`).
- `energy_conservation_rough_metals_and_dielectrics`: all 10 white metal & dielectric roughnesses (`0.05..1.00`) in `0.9926..1.0000`; gold `r = 0.50` `[0.9992, 0.7617, 0.3221]`; gray dielectric `r = 0.50` `[0.5097, 0.5097, 0.5097]`.
- `point_light_ggx_diffuse_matches_cpu_analytic`: dielectric `r = 0.35` GPU `[0.35923, 0.20112, 0.11478]` vs CPU `[0.35960, 0.20133, 0.11490]` (`0.10%`); gold metal `r = 0.35` GPU `[0.04150, 0.02710, 0.00739]` vs CPU `[0.04161, 0.02717, 0.00741]` (`0.26%`).
- `emissive_triangle_ggx_diffuse_matches_cpu_f64`: `r = 0.4` GPU `[0.56348, 0.25968, 0.06550]` vs CPU `[0.56327, 0.25934, 0.06532]` (`0.04%`).
- `cornell_box_lambertian_matches_cpu_f64_reference`: all 7 projected radiometric probes matched independent CPU `f64` solver within relative noise tolerance (`probe_relative_tolerance`).
- `cornell_box_ior_1_5_ggx_diffuse_matches_cpu_f64_reference`: all 7 probes at `ior = 1.5` (the real-scene GGX + Kulla-Conty + diffuse branch) matched CPU `f64` reference (`ceiling_indirect` `0.092/0.074/0.015` vs `0.089/0.072/0.015`; `back_wall_upper` `0.310/0.208/0.061` vs `0.313/0.208/0.061`; `tall_box_red_bleed` `0.086/0.011/0.003` vs `0.086/0.009/0.002`).
- `cornell_relative_tolerance_rejects_10_percent_albedo_gain`: unit test verifying a `+10%` albedo gain fails on every lit probe.
- `bounce_cap_8_vs_16_bias_measured`: Cornell Box `max_bounces = 8` vs `16` non-emitter mean luma `0.07062` vs `0.07090` (`rel_diff = -0.399%`).
- `two_consecutive_reference_runs_agree_within_noise`: Cornell Box 256 SPP seed 1 vs seed 2: `sRGB RMSE = 0.01537`, `PSNR = 36.27 dB`.
- `single_surface_studio_hdri_three_way_audit`: `CPU_f64 = [0.3294, 0.3388, 0.3756]`, `RefPT = [0.3302, 0.3395, 0.3765]` (`1.0021×`), `RT_bindless = [0.1052, 0.1088, 0.1191]` (`0.3205×`).
- `single_surface_occluded_corridor_three_way_audit`: proves `RefPT` blocks occluded orange point light, shipped `RT_bindless` leaks unshadowed point light (`R > 2*B`), and forced `rt_gi = true` leaks `2.26×` sky luminance.
- `furnace_validator_fails_on_biased_radiance`: unit test confirming rejection of `±3%` energy bias.
- `existing_restir_pt_audit_fails_honest_reference_criteria` (`#[ignore]`): run explicitly with `--ignored`.

`require_rt_gpu()` skips ONLY when `RenderError::NoAdapter` is returned (no adapter supports `EXPERIMENTAL_RAY_QUERY`) and `AETHER_REQUIRE_GPU` is unset; any other device-open error panics and fails the test. With `AETHER_REQUIRE_GPU=1`, missing hardware RT also fails loudly.

## Python Unit Tests

```powershell
.\tools\refcompare\.venv\Scripts\python.exe -m unittest discover -s tools/refcompare -p "test_*.py" -v
```
