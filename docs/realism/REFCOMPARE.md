# Reference-Compare Rig (`refcompare`)

The Pillar A reference-compare rig measures Aether's real-time rendering output against an unbiased offline path-traced reference (`OfflineReferencePathTracer`) of the same scene and camera, and scores external engine captures (such as Unreal Engine) using the same command and schema.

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
   Dependencies: `numpy`, `scipy`, `scikit-image`, `Pillow`, `flip-evaluator` (official NVIDIA FLIP).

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

### Outputs Written Under `evidence/realism/<date>-<scene>/`

1. `realtime.png` — real-time frame after fixed warm-up (`--warmup 24`).
2. `reference.png` — converged `OfflineReferencePathTracer` frame of the same scene and camera (plus `reference_run2.png` when `--second-ref-seed` is provided).
3. `error_heatmap.png` — NVIDIA FLIP magma perceptual error map (`0.0` black = identical, `1.0` bright yellow = maximum perceptual error), plus `comparison_strip.png` (`reference | realtime | error_heatmap`).
4. Temporal-stability metrics in `result.json` — measured on 12 static frames and 16 post-move settle frames after a 10-frame smooth lateral camera excursion and exact pose return. Pass `--keep-temporal-frames` to retain intermediate `temporal/*.png` frames on disk.
5. `result.json` — schema `aether.refcompare/1`, holding FLIP (`mean`, `weighted_median`, `q1`, `q3`, `p95`, `p99`, `min`, `max`), SSIM (`luma`, `rgb`), PSNR (`srgb_db`, `linear_db`), RMSE/MAE/luma ratio, temporal stability, 2-run reference Monte Carlo noise, exact command, resolution, sample counts, GPU, backend, real-time frame time (`p50`, `p95`, `mean`), commit hash, and SHA-256 checksums of all output images.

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

## Reference Honesty Proof

### Why Existing `PathTracerConfig` ("ReSTIR-PT") Was Rejected

An automated GPU audit (`existing_restir_pt_audit_fails_honest_reference_criteria` in `crates/aether-render/tests/reference_pt_honesty.rs`) verified on the RTX 5060 Ti that the existing `PathTracerConfig` fails the white-furnace test at `mean = 0.95501` (`-4.5%` energy loss), due to single-scattering GGX without multiscattering compensation, `Rgba16Float` running-mean quantization, firefly clamping (`14.0`), and bilateral spatial filtering.

### `OfflineReferencePathTracer` Automated GPU Verification

`crates/aether-render/src/reference_pt.rs` implements a brute-force progressive hardware `wgpu_ray_query` path tracer with 32-bit float accumulation, Kulla-Conty (2017) 64×64 multiscattering GGX LUT, energy-conserving dielectric-diffuse coupling, 2D CDF HDRI panorama importance sampling + power-heuristic MIS, emissive-triangle MIS, alpha-mask testing, tangent-space normal maps, no denoiser, no temporal reuse, and no firefly clamping.

Run the automated GPU honesty suite:

```powershell
$env:AETHER_REQUIRE_GPU = "1"
cargo test -p aether-render --test reference_pt_honesty -j 4 -- --nocapture
```

Measured results on NVIDIA GeForce RTX 5060 Ti (Vulkan, 7/7 passed in 5.26 s):
- `white_furnace_diffuse_sphere_uniform_within_1_percent`: PBR dielectric `r = 1.0` `mean = 0.99944` (`center = 0.99950`, `limb = 0.99940`, `std = 0.00671`); Pure Lambertian `mean = 0.99973` (`std = 0.00074`).
- `white_furnace_panorama_mis_uniform_within_1_percent`: 64×32 uniform HDRI panorama with yaw `27.5°` + MIS: `mean = 0.99918` (`center = 0.99922`, `limb = 0.99871`, `std = 0.01810`).
- `energy_conservation_rough_metals_and_dielectrics`: all 10 white metal & dielectric roughnesses (`0.05..1.00`) in `0.9926..1.0000`; gold `r = 0.50` `[0.9992, 0.7617, 0.3221]`; gray dielectric `r = 0.50` `[0.5097, 0.5097, 0.5097]`.
- `cornell_box_matches_published_reference`: all 7 projected radiometric probes matched an independent CPU `f64` 32,768-SPP Monte Carlo solver (ceiling emitter `[17.000, 12.000, 4.000]` exact, back wall `[0.308, 0.205, 0.060]` vs `[0.308, 0.209, 0.061]`, green wall `[0.050, 0.108, 0.007]` exact, tall box red GI bleed `[0.086, 0.010, 0.003]` vs `[0.083, 0.007, 0.002]`).
- `two_consecutive_reference_runs_agree_within_noise`: Cornell Box 256 SPP seed 1 vs seed 2: `sRGB RMSE = 0.01537`, `PSNR = 36.27 dB`.
- `existing_restir_pt_audit_fails_honest_reference_criteria`: confirmed failure at `0.95501`.
- `furnace_validator_fails_on_biased_radiance`: confirmed rejection of `±3%` energy bias.

On a machine without a hardware ray-query GPU (and without `AETHER_REQUIRE_GPU=1`), the GPU tests print `SKIPPED: no hardware ray-query GPU adapter available`. With `AETHER_REQUIRE_GPU=1`, missing hardware RT fails loudly.

## Python Unit Tests

```powershell
.\tools\refcompare\.venv\Scripts\python.exe -m unittest discover -s tools/refcompare -p "test_*.py" -v
```
