# Render core parity status (renderer integrator)

Measured on one dev machine (NVIDIA GPU, Vulkan, contended by other builds and a stray editor process). Timings are noisy.

## Startup (package A)

| item | status | evidence |
|---|---|---|
| Pipeline cache (Vulkan) | real | `pso.rs`, tests `corrupt_truncated_or_mismatched_blobs_are_ignored`, `standard_scene_creates_no_pipelines_after_first_frame` |
| Pipeline cache on DX12 | not possible | `wgpu::util::pipeline_cache_key` returns `None` for DX12, so no cache. `studio --dx12 --startup-timing --capture-png`: `pso_cache:false`, 38 pipelines took 1.8 to 2.6 s, and `device_ready` to `pipelines_ready` took 10 to 47 s (shader compilation through DXC, not pipeline creation). Not fixed. |
| Shared instance and adapter | real | `shared_instance`/`shared_adapter` in `lib.rs`, used by host, viewport and player. The second `request_adapter` dropped from ~275 ms to ~6 ms. |
| Duplicate renderer in `StudioApp::new` | **not removed** | `aether-host` opens a renderer for the agent session and the viewport opens another (~370 ms for the second). Removing it means making `NativeAgentSession::renderer` lazy (377 uses in `aether-host/src/app.rs`). |
| Background pre-warm of optional-feature pipelines | **not done** | The standard scenes already create 0 pipelines after the first frame; a first-time feature enable can still compile. |
| Targets: cold < 2.0 s, warm < 1.0 s to first frame | **not met** | Vulkan editor `--capture-png`, 5 runs each. Cold first frame: 4770 (first run after a rebuild), 1530, 1259, 1450, 2732 ms. Warm: 1182, 1622, 1291, 2502, 1675 ms. Best warm 1.12 s. Player offscreen smoke (`--scene scenes/weather_lab.aether --smoke-frames 3`): 915 and 869 ms warm; 38 s on the very first run of a new binary (76 pipelines, cold driver cache). |

## Scalability and player wiring (package B)

| id | status | evidence |
|---|---|---|
| rnd.scalability.presets | real (no settings UI or saved config) | `scalability.rs` (`low\|medium\|high\|ultra\|auto`, tests `explicit_levels_map_to_graphics_presets`, `rt_is_never_requested_without_ray_query`, `auto_follows_gpu_class`). Player `--quality` opens the surface and offscreen renderer with ray queries when the level needs them and the GPU has them, then applies the preset (also after window-resize reopen). Editor `--quality` resolves identically in `StudioConfig::parse_args`. |
| rnd.post.auto_exposure (player) | real, Balanced and up | Verified by a GPU test (`auto_exposure_*` in the TAA offscreen renderer): bright and dark scenes converge to a luma gap of 16 versus 76 with it off. The Balanced preset now enables it (EV100 -2 to 6); the Performance preset has none. Adaptation uses a fixed dt of 1/60 s, not wall time. |
| rnd.post.vendor_upscalers (player) | partial | Player has `--upscaler off\|auto\|fsr\|dlss\|xess\|taa` and `--upscale-quality` (`UpscalerOverride`, applied after the preset; CLI parse test). Not verified that a vendor SDK engages on real hardware; there is no Vulkan vendor path. |
| scene light extraction (player) | real, verified | `scene_runtime.rs` test `scene_lights_are_extracted_into_the_render_snapshot` checks sun, point and spot reach the snapshot. Editor path carries `directional_light`, `point_lights` and per-entity `cast_shadows`. Emissive-triangle extraction is not done. |

## Default image (package C)

Default tone map is now ACES-fitted filmic (was Reinhard) and the default sky ambient is dimmer (`DEFAULT_SKY_ZENITH`/`DEFAULT_SKY_GROUND`). Example: `cargo run -p aether-render --example default_look -- out.png`. Luma standard deviation on the test scene rose from 22.4 to 33.7 (mean 90.5 to 83.3). Shadows (package D) now ground the objects. AgX was not made the default.

## Raster shadows (package D)

| id | status | evidence |
|---|---|---|
| rnd.shadow.csm / vsm_directional | real on the PBR and bindless (editor snapshot) paths | `shadow_gpu.rs`: 1 to 4 sphere-fitted cascades with texel snapping, Depth32Float array, blend band, normal-offset and slope bias, comparison sampler, PCF (8 or 16 rotated Poisson taps) or PCSS. Cascades re-render only when their signature changes. Raster shadows run only when ray queries are off. 8 GPU tests in `tests/shadow_maps_gpu.rs` (lit/shadowed luma, per-cascade correctness, static scene re-renders nothing, snapshot path, contact, disable). |
| rnd.shadow.vsm_local | real (spot and point) | Atlas of tiles (point = 6 faces, spot = 1), budget with LRU, per-tile signature caching, scissored clear. Sampled in the PBR and bindless shaders. |
| contact shadows | real | camera-depth copy plus a 14-step screen-space march toward the sun in the PBR shader; test shows an effect with a coarse cascade. |
| shadow pass timing | real | `shadow_maps` mark in `PassProfiler`; `examples/shadow_bench.rs`. At 2560x1440, 436 casters, moving camera (worst case): ultra 0.207 ms, high 0.142 ms, medium 0.116 ms, low 0.021 ms GPU; static camera about 0.001 ms. |
| not covered | not done | casters for micromesh, open world, VR custom view-proj and skinned meshes; local-light shadows in the hardware-bindless shader (sun cascades are sampled there); visbuffer receiver path. |

Visual check: `examples/default_look.rs` (`--matte-ground`, `--no-shadows`) shows the cubes grounded by contact and cast shadows; the before/after PNGs were inspected by eye.

## Per-pass GPU timing (package E)

| id | status | evidence |
|---|---|---|
| per-pass timestamps | real for the main frame | `gpu_timing.rs::PassProfiler`, 21 section marks in `draw_timed_ex_inner` (atmosphere to post), `Renderer::pass_timings()`, JSON from `PassTimings::to_json`, printed by `studio --startup-timing --capture-png`. Tests `frame_reports_per_pass_gpu_timings`, `sections_are_deltas_between_marks_and_repeats_are_summed`. Sections are frame stages, not every individual render or compute pass inside a stage. |

## Frame structure decision

I did not introduce a render graph. The frame function is already split into commented pass sections, and each now ends with a `gpu_timing::mark` line, which is the hook point for new passes. A graph with transient target reuse (competitive target 10) was judged too risky to land next to the other changes.
