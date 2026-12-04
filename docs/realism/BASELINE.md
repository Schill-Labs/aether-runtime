# Aether Realism Baseline (Pillar A)

Measured on **NVIDIA GeForce RTX 5060 Ti** (Vulkan backend), commit `b9eaab91325369481b7fb063ab4b873675d7228b`, resolution `1280x720`, ACES Filmic tone mapping (`exposure = 1.0`), 24 real-time warm-up frames, 16 timed real-time frames, 12 static + 10 move + 16 settle temporal frames, and `OfflineReferencePathTracer` at `256 SPP` (`max_bounces = 8`, no denoiser, no temporal reuse, no firefly clamping).

## Per-Scene, Per-Camera Baseline Table

| Scene | Camera | Resolution | Ref SPP | 2-Run Ref Noise (FLIP / PSNR / RMSE) | FLIP Mean | FLIP p95 | SSIM (luma) | PSNR (sRGB dB) | Linear Luma Ratio (RT/Ref) | Static Temporal (`mean_u8` / `p99_u8` / `%>1`) | Settle Temporal (`p99_u8` / `%>1` / `frames`) | RT Frame Time (`p50` / `p95` ms) | Ref Time (ms) | Evidence |
|---|---|---|---:|---|---:|---:|---:|---:|---:|---|---|---:|---:|---|
| `photoreal_studio` | `hero` | 1280x720 | 256 | `0.0265` / `35.23 dB` / `0.0173` | 0.4220 | 0.6749 | 0.7071 | 14.25 | 0.281 | `0.33` / `6.82` / `4.50%` | `7.00` / `4.54%` / `1` | 7.26 / 11.48 | 3402.1 | `evidence/realism/2026-12-04-photoreal_studio/` |
| `photoreal_studio` | `closeup` | 1280x720 | 256 | — | 0.4254 | 0.7813 | 0.7023 | 13.84 | 0.292 | `0.43` / `7.82` / `6.57%` | `8.00` / `6.66%` / `1` | 3.10 / 24.88 | 3158.2 | `evidence/realism/2026-12-04-photoreal_studio-closeup/` |
| `sponza` | `hero` | 1280x720 | 256 | `0.0320` / `35.74 dB` / `0.0163` | 0.4440 | 0.8301 | 0.4510 | 14.84 | 1.913 | `6.44` / `85.18` / `80.84%` | `85.75` / `81.00%` / `1` | 7.99 / 9.65 | 7830.7 | `evidence/realism/2026-12-04-sponza/` |
| `sponza` | `holdout` | 1280x720 | 256 | — | 0.5882 | 0.9317 | 0.0973 | 12.00 | 9.249 | `2.87` / `33.18` / `66.52%` | `33.88` / `67.02%` / `1` | 6.14 / 7.01 | 7243.2 | `evidence/realism/2026-12-04-sponza-holdout/` |
| `arena` | `hero` | 1280x720 | 256 | `0.0255` / `32.06 dB` / `0.0249` | 0.1470 | 0.4474 | 0.8899 | 23.68 | 0.879 | `0.45` / `2.09` / `1.21%` | `2.12` / `1.22%` / `1` | 3.89 / 5.79 | 1460.7 | `evidence/realism/2026-12-04-arena/` |
| `arena` | `close_emissive` | 1280x720 | 256 | — | 0.1525 | 0.5566 | 0.8943 | 22.68 | 0.922 | `0.49` / `2.45` / `1.35%` | `2.50` / `1.38%` / `1` | 3.48 / 4.88 | 1712.4 | `evidence/realism/2026-12-04-arena-close_emissive/` |

**Reference Monte Carlo Noise Statement (`256 SPP`, seed `1` vs seed `2`)**:
- `photoreal_studio` (`hero`): FLIP = `0.0265` (`p95 = 0.0696`), PSNR = `35.23 dB`, sRGB RMSE = `0.0173`.
- `sponza` (`hero`, 262,267 triangles): FLIP = `0.0320` (`p95 = 0.0844`), PSNR = `35.74 dB`, sRGB RMSE = `0.0163`.
- `arena` (`hero`, 36 emissive triangles): FLIP = `0.0255` (`p95 = 0.1086`), PSNR = `32.06 dB`, sRGB RMSE = `0.0249`.
- In every scene, real-time vs reference error (`FLIP 0.1470–0.5882`) is **5.8× to 18.4× larger** than the 2-run reference Monte Carlo noise floor (`FLIP 0.0255–0.0320`).

---

## Rendering Backlog: Worst Visible Differences (Real-Time vs Converged Reference)

Ordered by observed perceptual error across the 6 baseline captures (`comparison_strip.png` and `error_heatmap.png`):

1. **Unoccluded sky-IBL light leaking in covered interiors (`sponza` `holdout` and `hero`)**
   - **Observed**: In `sponza` `holdout`, the covered stone arcade corridor and vaults are `9.25×` brighter in linear luminance (`FLIP = 0.5882`, `SSIM = 0.0973`, `PSNR = 12.00 dB`) than the path-traced reference. In `sponza` `hero`, the upper back gallery, lion-head alcove, and foreground right arch are washed out (`linear_luma_ratio = 1.913`, `FLIP p95 = 0.8301`) with cool-gray ambient light that passes straight through solid roofs and arches.
   - **Action**: Replace unoccluded global sky-IBL fill in `pbr.rs` / `half_res_gi.rs` with ray-traced sky-visibility attenuation and multi-bounce diffuse GI so interior cavities darken accurately when occluded from the sky.

2. **Severe HDRI environment energy loss on diffuse and rough-metal surfaces (`photoreal_studio` `hero` and `closeup`)**
   - **Observed**: Under `studio_small_08_2k.hdr` with zero directional sun, the real-time path loses ~71% of linear luminance (`linear_luma_ratio = 0.281` on `hero`, `0.292` on `closeup`; `FLIP = 0.4220` / `0.4254`, `PSNR = 14.25` / `13.84 dB`). The studio floor, wooden lantern post, stone pedestal, and brushed iron brackets are heavily under-lit, the brushed iron brackets crush near black, and the soft studio shadow cast onto the floor is barely visible. Meanwhile, the `#252b35` background (`FLIP = 0.000`) and emissive lantern glass match closely.
   - **Action**: Audit `environment.rs` HDRI peak extraction / residual convolution, `pbr.rs` IBL diffuse/specular scaling, and `half_res_gi.rs` HDRI sampling (confirmed unbiased in `OfflineReferencePathTracer` via `white_furnace_panorama_mis_uniform_within_1_percent` at `mean = 0.99918`).

3. **Severe static temporal flicker on high-frequency textured geometry (`sponza` `hero` and `holdout`)**
   - **Observed**: On a completely static camera in `sponza` `hero`, `80.84%` of pixels change by more than `1/255` per frame (`static_mean_abs_diff_8bit = 6.44`, `static_p99_abs_diff_8bit = 85.18/255`, `static_consecutive_psnr_db = 24.67 dB`). In `sponza` `holdout`, `66.52%` of pixels exceed `1/255` (`p99 = 33.18/255`). The settle curve exhibits an exact 8-frame repeating cycle (`6.07, 7.80, 6.96, 4.83, 7.21, 6.82, 6.07, 6.09, ...`), indicating Halton-8 TAA subpixel jitter is not converging on high-frequency stone/fabric/foliage details and RT-GI/shadow inputs.
   - **Action**: Inspect `taa.wgsl` neighborhood clamping, velocity/depth rejection, and `half_res_gi.rs` temporal accumulation on static frames so static-camera `p99` drops below `4/255` and `static_flicker_pct_gt1` drops below `5%`.

4. **Missing emissive-mesh area lighting and glossy reflections (`arena` `hero` and `close_emissive`)**
   - **Observed**: The emissive `gold_emit` arch (`emissive_factor = [3.6, 2.4, 0.6]`, 36 triangles) produces zero indirect diffuse illumination and zero glossy reflection on the `ground_glossy` floor (`roughness = 0.24`), rear `metal_dark` monolith, center ice pillar, and `teal_glass` sphere in `realtime.png`. Error heat-maps show `FLIP p99 = 0.922` (`hero`) and `0.957` (`close_emissive`) concentrated directly beneath the arch and on the rear metallic monolith face.
   - **Action**: Sample emissive mesh triangles in RT-GI / RT-reflections (or inject emissive mesh proxies into ReSTIR DI/GI) so emissive surfaces illuminate and reflect onto nearby glossy and diffuse surfaces.

5. **Missing warm multi-bounce color bleed (`sponza` `hero`)**
   - **Observed**: In `reference.png`, sunlight and the four warm braziers bounce amber-gold light across the stone courtyard floor and colonnade arches. In `realtime.png`, the courtyard floor and upper stonework read cold gray-tan, lacking warm indirect bounce saturation.
   - **Action**: Increase multi-bounce indirect diffuse color transfer in `half_res_gi.rs` / radiance cache so sunlit stone and brazier-lit arches transfer warm bounce radiance.

6. **Coarse stippled shadow edges on glossy floors (`arena` `hero` and `close_emissive`)**
   - **Observed**: Shadow boundaries cast by the monoliths and arch onto `ground_glossy` show visible stippled noise along penumbra edges in `realtime.png`, whereas `reference.png` resolves smooth area-light and sun-disk penumbras.
   - **Action**: Improve shadow-ray sampling stratification and spatial-temporal shadow denoising on low-roughness surfaces (`roughness < 0.3`).
