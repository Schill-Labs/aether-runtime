# Aether Realism Baseline (Pillar A)

Measured on **NVIDIA GeForce RTX 5060 Ti** (Vulkan backend), commit `87dfca44ac48becf1add9a115df5ba4d205370e5`, resolution `1280x720`, ACES Filmic tone mapping (`exposure = 1.0`), shipped real-time renderer configuration (`ssr = true`, `bounce_field = true`, `rt_gi = false`, `rt_shadows = true`, `rt_skylight_samples = 4`, `rt_reflection_samples = 1`, `taa = true`, matching `crates/aether-host/src/app.rs:594-597,2543`), 24 real-time warm-up frames, 16 GPU-timestamped frames via `Renderer::profile_gpu_frames` (plus 16 wall-clock+readback frames reported separately), 12 static + 10 move + 16 settle temporal frames (SHA-256 hashed in `result.json`), and `OfflineReferencePathTracer` at `256 SPP` (`max_bounces = 8`, no denoiser, no temporal reuse, no firefly clamping). Two-seed reference noise was measured on the primary (`hero`) camera of each scene; secondary cameras (`closeup`, `holdout`, `close_emissive`) ran single-seed `256 SPP`.

> Note on `git_dirty` in these 6 baseline `result.json` files: the 6 runs were captured sequentially on clean commit `87dfca4`, overwriting previously-committed `evidence/realism/2026-12-04-*` PNGs before `refcompare.py` was updated to exclude `evidence/` from `git status`; `git_dirty_files` in each JSON lists only overwritten files under `evidence/realism/`.

## Per-Scene, Per-Camera Baseline Table

| Scene | Camera | Resolution | Ref SPP | 2-Run Ref Noise (FLIP / PSNR / RMSE) | FLIP Mean (Med / p95) | SSIM (luma) | PSNR (sRGB dB) | Linear Luma Ratio (RT/Ref) | Static Temporal (`mean_u8` / `p99_u8` / `%>1`) | Settle Temporal (`p99_u8` / `%>1` / `frames_to_settle`) | GPU Time (`p50` / `p95` ms) | Wall+Readback (`p50` ms) | Ref Time (ms) | Evidence |
|---|---|---|---:|---|---|---:|---:|---:|---|---|---:|---:|---:|---|
| `photoreal_studio` | `hero` | 1280x720 | 256 | `0.0265` / `35.23 dB` / `0.0173` | `0.4262` (`0.5790` / `0.7267`) | 0.6204 | 13.79 | 0.261 | `2.31` / `46.82` / `15.39%` | `46.88` / `15.39%` / `None` | `0.50` / `8.66` | 8.78 | 7568.2 | `evidence/realism/2026-12-04-photoreal_studio/` |
| `photoreal_studio` | `closeup` | 1280x720 | 256 | — | `0.4353` (`0.5879` / `0.9027`) | 0.6166 | 13.10 | 0.255 | `2.71` / `58.64` / `14.82%` | `58.62` / `14.81%` / `None` | `0.51` / `8.70` | 3.29 | 5584.1 | `evidence/realism/2026-12-04-photoreal_studio-closeup/` |
| `sponza` | `hero` | 1280x720 | 256 | `0.0307` / `36.08 dB` / `0.0157` | `0.2209` (`0.1596` / `0.7276`) | 0.6009 | 19.21 | 1.221 | `6.68` / `100.64` / `69.48%` | `100.88` / `69.60%` / `None` | `18.85` / `49.54` | 20.24 | 22845.1 | `evidence/realism/2026-12-04-sponza/` |
| `sponza` | `holdout` | 1280x720 | 256 | — | `0.1776` (`0.0443` / `0.7121`) | 0.5916 | 20.30 | 2.250 | `1.35` / `35.09` / `27.24%` | `35.50` / `27.40%` / `None` | `10.26` / `19.73` | 18.89 | 16934.4 | `evidence/realism/2026-12-04-sponza-holdout/` |
| `arena` | `hero` | 1280x720 | 256 | `0.0255` / `32.06 dB` / `0.0249` | `0.1733` (`0.1109` / `0.5518`) | 0.7943 | 21.42 | 0.871 | `1.90` / `25.36` / `28.79%` | `25.50` / `28.83%` / `None` | `0.79` / `8.48` | 9.62 | 2571.2 | `evidence/realism/2026-12-04-arena/` |
| `arena` | `close_emissive` | 1280x720 | 256 | — | `0.2219` (`0.1471` / `0.6400`) | 0.7992 | 19.46 | 0.888 | `1.73` / `34.64` / `23.83%` | `35.00` / `23.91%` / `None` | `1.33` / `3.22` | 5.23 | 2258.1 | `evidence/realism/2026-12-04-arena-close_emissive/` |

**Reference Monte Carlo Noise Statement (`256 SPP`, seed `1` vs seed `2`)**:
- `photoreal_studio` (`hero`): FLIP = `0.0265` (`p95 = 0.0696`), PSNR = `35.23 dB`, sRGB RMSE = `0.0173`.
- `sponza` (`hero`, 262,267 triangles): FLIP = `0.0307` (`p95 = 0.0797`), PSNR = `36.08 dB`, sRGB RMSE = `0.0157`.
- `arena` (`hero`, 36 emissive triangles): FLIP = `0.0255` (`p95 = 0.1086`), PSNR = `32.06 dB`, sRGB RMSE = `0.0249`.
- Across all 6 views, real-time vs reference error (`FLIP 0.1733–0.4353`) is **6.8× to 16.4× larger** than the 2-run reference Monte Carlo noise floor (`FLIP 0.0255–0.0307`).
- Under the absolute settle threshold (`mean_u8 <= 0.50` and `p99_u8 <= 4.0`), `frames_to_settle` is `None` on all 6 views because shipped 4-ray skylight + 1-ray reflection + Halton-8 TAA leaves `static_p99 = 25.36–100.64/255`.

---

## Single-Light, Single-Surface Attribution (CPU `f64` vs Reference vs Real-Time)

Before attributing any large luminance gap in the backlog to either renderer, both major discrepancies (`photoreal_studio` luma ratio `0.261` and `sponza` `holdout` luma ratio `9.25` -> `2.25`) were isolated on single-surface test scenes and checked against an independent CPU `f64` solver in `crates/aether-render/tests/reference_pt_honesty.rs`:

| Audit Test | Setup | CPU `f64` Linear RGB | `OfflineReferencePathTracer` Linear RGB | Real-Time (`bindless.rs`) Linear RGB | Attribution & Root Cause |
|---|---|---|---|---|---|
| `single_surface_studio_hdri_three_way_audit` | Matte gray plane (`albedo=0.5`, `r=1.0`, `ior=1.5`) lit only by `studio_small_08_2k.hdr` (100% sky, zero directional sun) | `[0.3294, 0.3388, 0.3756]` | `[0.3302, 0.3395, 0.3765]` (**1.0021×** CPU) | `[0.1052, 0.1088, 0.1191]` (**0.3205×** CPU) | **Real-time bug (`bindless.rs`)**. `environment.rs::extract_hdri_lights` subtracts ~68% of HDRI softbox peak energy from the IBL cubemaps into `env_lights` (`@group(2) @binding(5)`). Legacy `pbr.rs` evaluates `env_lights`, but `crates/aether-render/src/bindless.rs:2177-2186` never reads `env_lights`. |
| `single_surface_occluded_corridor_three_way_audit` | Matte gray plane under an opaque ceiling + side baffle blocking an orange point light `[40, 14, 2]`, lit by cool blue sky | — (exact occlusion verified by `RefPT`) | `[0.0776, 0.0887, 0.1202]` (`B > R`, baffle blocks orange light) | Shipped (`rt_gi=false`, `sky=4`): `[0.0892, 0.0612, 0.0430]` (`R > 2*B`); Old harness (`rt_gi=true`, `sky=2`): `[0.1890, 0.1981, 0.2593]` (**2.26×** luma leak) | **Two separate bugs**: (1) Old harness forcing `rt_gi=true` triggered `ray_shadows.rs:575,609` (`if frame.rt_params.w > 0.5 { return 1.0; }`), which disabled all `skylight_visibility` and `specular_visibility` in `bindless.rs` (causing the old `9.25×` Sponza holdout ratio); restoring shipped `rt_gi=false` dropped Sponza `holdout` FLIP from `0.5882` to `0.1776`. (2) Remaining `2.25×` Sponza corridor over-brightness is a **real-time bug**: `crates/aether-render/src/bindless.rs:2334-2374` evaluates point lights with zero `point_visibility` shadow rays, so brazier point lights leak straight through solid stone pillars and curtains. |

---

## Rendering Backlog: Worst Visible Differences (Real-Time vs Converged Reference)

Ordered by observed perceptual error across the 6 shipped-configuration baseline captures (`comparison_strip.png` and `error_heatmap.png`):

1. **Missing `env_lights` HDRI peak evaluation in `bindless.rs` (`photoreal_studio` `hero` and `closeup`)**
   - **Observed**: Under `studio_small_08_2k.hdr` with zero directional sun, the real-time path loses ~74% of linear luminance (`linear_luma_ratio = 0.261` on `hero`, `0.255` on `closeup`; `FLIP = 0.4262` / `0.4353`, `PSNR = 13.79` / `13.10 dB`). The studio floor, wooden lantern post, stone pedestal, and brushed iron brackets are heavily under-lit and the softbox floor shadow is absent. Proven to be a real-time bug (`RefPT` matches `CPU_f64` at `1.0021×`, `RT_bindless` outputs `0.3205×`).
   - **Action**: Bind and evaluate `env_lights` (`@group(2) @binding(5)`) with RT shadow visibility in `crates/aether-render/src/bindless.rs`, matching `pbr.rs`, or stop subtracting extracted peaks from the cubemap when `env_lights` are not evaluated.

2. **Unshadowed point lights leaking through solid geometry in `bindless.rs` (`sponza` `holdout` and `hero`)**
   - **Observed**: With shipped `rt_gi = false` and `bounce_field = true`, Sponza `hero` FLIP improved from `0.4440` to `0.2209` and `holdout` FLIP improved from `0.5882` to `0.1776`, and warm courtyard color bleed returned (resolving prior backlog item 5). However, `sponza` `holdout` remains `2.250×` brighter than reference in linear luminance because `bindless.rs:2334-2374` evaluates the four brazier point lights with zero shadow rays (`point_visibility`), lighting occluded curtains and colonnade stone behind solid pillars.
   - **Action**: Add `point_visibility` ray-query shadow evaluation for point lights in `crates/aether-render/src/bindless.rs`.

3. **Static temporal noise on shipped 4-ray skylight + 1-ray reflection + Halton-8 TAA (all 6 views; worst in `sponza` `hero`)**
   - **Observed**: On a completely static camera, `frames_to_settle` is `None` on all 6 views under the absolute threshold (`mean_u8 <= 0.50` and `p99_u8 <= 4.0`). In `sponza` `hero`, `69.48%` of pixels change by more than `1/255` per frame (`static_mean_abs_diff_8bit = 6.68`, `static_p99_abs_diff_8bit = 100.64/255`, `static_consecutive_psnr_db = 23.80 dB`). Even in `photoreal_studio` `hero`, `static_p99 = 46.82/255` (`15.39% > 1/255`).
   - **Action**: Stabilize RT skylight/reflection temporal accumulation and `taa.wgsl` neighborhood clamping on static frames so static-camera `p99` drops below `4/255` and `mean_u8` drops below `0.50/255`.

4. **Missing emissive-mesh area lighting and glossy reflections (`arena` `hero` and `close_emissive`)**
   - **Observed**: The emissive `gold_emit` arch (`emissive_factor = [3.6, 2.4, 0.6]`, 36 triangles) produces zero indirect diffuse illumination and zero glossy reflection on the `ground_glossy` floor (`roughness = 0.24`), rear `metal_dark` monolith, center ice pillar, and `teal_glass` sphere in `realtime.png` (`FLIP = 0.1733` `hero`, `0.2219` `close_emissive`; `FLIP p95 = 0.5518` / `0.6400`).
   - **Action**: Sample emissive mesh triangles in RT reflections / bounce field (or inject emissive mesh proxies into direct/indirect lighting) so emissive surfaces illuminate and reflect onto nearby glossy and diffuse surfaces.

5. **SSR stair-stepping and banding artifacts on glossy surfaces (`arena` `hero` and `close_emissive`)**
   - **Observed**: With shipped `ssr = true`, `arena` `hero` FLIP increased from `0.1470` (SSR off) to `0.1733` (`close_emissive` `0.1525` -> `0.2219`), and `comparison_strip.png` shows visible screen-space ray-march stair-stepping/banding in reflections of the emissive arch and center monolith on `ground_glossy`.
   - **Action**: Add jittered/binary-refined SSR march steps or blend cleanly into RT reflections when SSR hit confidence is low.

*Resolved since prior capture*: Prior backlog item 5 (missing warm courtyard color bleed in `sponza` `hero`) was caused by the old harness disabling `bounce_field` and forcing `rt_gi = true`; restoring shipped `bounce_field = true` and `rt_gi = false` restored warm courtyard color bleed and reduced `sponza` `hero` FLIP from `0.4440` to `0.2209`.

---

## Challenger Verification (Visibly Wrong Image Detection)

Full report: `evidence/realism/2026-12-04-challenger/result.json` (`13/13` attacks caught, `all_caught: true`). Live GPU challenger captures with `realtime.png`, `error_heatmap.png`, `comparison_strip.png`, and `result.json` are committed under `evidence/realism/2026-12-04-challenger/`.

| Attack | Comparison | FLIP Mean (p95) | SSIM (luma / RGB) | PSNR (sRGB dB) | Linear Luma Ratio | Caught | Artifact Dir |
|---|---|---:|---:|---:|---:|---|---|
| Exposure `1.5x` (live GPU, `photoreal_studio`) | vs `realtime.png` | 0.1901 (0.2912) | 0.9517 / 0.9516 | 24.56 | 1.5800 | YES | `evidence/realism/2026-12-04-challenger/wrong_exposure_1_5x/` |
| Exposure `0.5x` (live GPU, `photoreal_studio`) | vs `realtime.png` | 0.2178 (0.3355) | 0.8556 / 0.8550 | 22.94 | 0.5594 | YES | `evidence/realism/2026-12-04-challenger/wrong_exposure_0_5x/` |
| Missing RT shadows (live GPU, `sponza`) | vs `realtime.png` | 0.5255 (0.8963) | 0.5409 / 0.4979 | 13.00 | 2.3509 | YES | `evidence/realism/2026-12-04-challenger/missing_shadows_sponza/` |
| Missing RT shadows (live GPU, `sponza`) | vs `reference.png` | 0.5697 (0.9572) | 0.4076 / 0.3782 | 11.83 | 2.8698 | YES | `evidence/realism/2026-12-04-challenger/missing_shadows_sponza/` |
| Shifted camera `0.15 m` (live GPU, `photoreal_studio`) | vs `realtime.png` | 0.0194 (0.0935) | 0.9489 / 0.9473 | 31.80 | 0.9983 | YES | `evidence/realism/2026-12-04-challenger/shifted_camera_studio/` |
| Shifted camera `0.15 m` (live GPU, `sponza`) | vs `realtime.png` | 0.2896 (0.8366) | 0.4410 / 0.4368 | 16.97 | 0.9999 | YES | `evidence/realism/2026-12-04-challenger/shifted_camera_sponza/` |
| Horizontal shift `2 px` (`sponza/reference.png`) | vs `reference.png` | 0.1317 (0.4413) | 0.6105 / 0.6303 | 21.82 | 1.0000 | YES | synthetic |
| Horizontal shift `10 px` (`sponza/reference.png`) | vs `reference.png` | 0.2741 (0.8428) | 0.4359 / 0.4572 | 16.79 | 1.0000 | YES | synthetic |
| RGB->BGR channel swap (`sponza/reference.png`) | vs `reference.png` | 0.3017 (0.8001) | 0.9604 / 0.5658 | 14.27 | 0.8163 | YES | synthetic |
| Gaussian blur `sigma = 3.0` (`sponza/reference.png`) | vs `reference.png` | 0.1261 (0.4056) | 0.6821 / 0.6956 | 24.57 | 0.8954 | YES | synthetic |
| Constant gray mean-luma (`sponza/reference.png`) | vs `reference.png` | 0.4773 (0.9623) | 0.3416 / 0.2873 | 14.26 | 0.4119 | YES | synthetic |
| Temporal static identical baseline (12 frames) | vs static `0.00` | `mean_u8 = 0.00`, `p99 = 0.00`, `%>1 = 0.00%` | — | 99.00 | — | YES | synthetic |
| Temporal flicker `+/-6/255` (12 frames) | vs static `0.00` | `mean_u8 = 11.77`, `p99 = 12.00`, `%>1 = 100.0%` | — | 26.68 | — | YES | synthetic |
| Temporal `1 px` crawl (12 frames) | vs static `0.00` | `mean_u8 = 2.32`, `p99 = 38.00`, `%>1 = 31.78%` | — | 30.29 | — | YES | synthetic |
