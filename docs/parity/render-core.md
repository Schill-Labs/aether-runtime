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
| rnd.post.auto_exposure (player) | real | auto exposure is part of the High and Ultra presets, now applied by the player. |
| rnd.post.vendor_upscalers (player) | partial | the presets set the upscaler config (`Auto`); not verified that a vendor SDK engages in the player, and there is no Vulkan path. |
| scene light extraction | already present | `scene_runtime.rs:526` builds sun, point and spot lights and the player applies the snapshot each frame; unchanged. Emissive-triangle extraction is not done. |

## Default image (package C)

Default tone map is now ACES-fitted filmic (was Reinhard) and the default sky ambient is dimmer (`DEFAULT_SKY_ZENITH`/`DEFAULT_SKY_GROUND`). Example: `cargo run -p aether-render --example default_look -- out.png`. Luma standard deviation on the test scene rose from 22.4 to 33.7 (mean 90.5 to 83.3). Without shadows the scene is still flat: the floor reads as a uniform tinted plane. AgX was not made the default.

## Raster shadows (package D)

| id | status | evidence |
|---|---|---|
| rnd.shadow.csm / vsm_directional | **partial: CPU core only** | `shadow_maps.rs`: cascade splits, sphere-fitted cascades with stable texel snapping, cascade selection with blending. Tests: `camera_rotation_does_not_change_cascade_size`, `camera_translation_moves_the_shadow_map_in_whole_texels`, `every_frustum_point_lands_inside_its_cascade`, `cascade_selection_blends_only_near_the_far_edge`. No GPU depth pass, no sampling in the PBR, bindless or visbuffer shaders, so there are still **no shadows on non-RT paths**. |
| rnd.shadow.vsm_local | **partial: CPU core only** | `ShadowAtlas` (tile budget, LRU eviction, per-tile signatures so static tiles are not re-rendered). Tests `atlas_*`. No GPU atlas. |
| PCF/PCSS, contact shadows, shadow pass timing | not done | |

Plan for the GPU part: put the shadow resources into the environment bind group (group 2, bindings 6 to 8) so PBR, bindless and visbuffer all see them, and replace the non-RT `sun_visibility` stub in `ray_shadows.rs`.

## Per-pass GPU timing (package E)

| id | status | evidence |
|---|---|---|
| per-pass timestamps | real for the main frame | `gpu_timing.rs::PassProfiler`, 21 section marks in `draw_timed_ex_inner` (atmosphere to post), `Renderer::pass_timings()`, JSON from `PassTimings::to_json`, printed by `studio --startup-timing --capture-png`. Tests `frame_reports_per_pass_gpu_timings`, `sections_are_deltas_between_marks_and_repeats_are_summed`. Sections are frame stages, not every individual render or compute pass inside a stage. |

## Frame structure decision

I did not introduce a render graph. The frame function is already split into commented pass sections, and each now ends with a `gpu_timing::mark` line, which is the hook point for new passes. A graph with transient target reuse (competitive target 10) was judged too risky to land next to the other changes.
