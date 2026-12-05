# Agent Eyes and Proof Tools (`aether.agent.v1`)

Perception and headless playtest verification tools exposed identically over HTTP `POST /aether/call`, MCP stdio (`tools/list`, `tools/call`, `aether://engine/schemas`), `--agent-stdio`, and in-process `NativeAgentSession::call`.

All measurements below were captured on `NVIDIA GeForce RTX 5060 Ti` (Vulkan) via:

```bash
python tools/agent_eyes/verify_eyes_and_proof.py --date 2026-12-04
```

Evidence directory: `evidence/agent/eyes/2026-12-04/` (`result.json`, `existing_tools_audit.json`, `challenger_report.json`, and captured PNG/buffer/recording artifacts).

---

## Existing Tool Audit Summary

Live audit recorded in `evidence/agent/eyes/2026-12-04/existing_tools_audit.json` (32 probes against `agent_demo` and `public/scenes/photoreal-studio/Lantern.glb`):

- **Working real tools (kept, not duplicated)**: `native_render_status`, `native_profile_gpu`, `native_live_profiler`, `native_engine_introspect`, `native_graphics_capabilities`, `world_hash`, `native_render_frame`, `native_capture_png`, `capture_diagnostic` (beauty, albedo, depth, lighting_heatmap, wireframe), `list_scenes`, `observe`, `native_scene_graph`, `native_pick_object`, `native_raycast`, `audit_overlaps`, `playtest_critic`, `sim_step`, `native_physics_step` (aether & parry3d), `native_import_asset`.
- **Constant-based stub (not built on)**: `scorecard`.
- **Gaps filled by the 7 tools below**:
  - `native_capture_png` had no named camera, no custom resolution, no `frame_ms`, and no path sandbox.
  - `capture_diagnostic` resampled custom resolutions on CPU and had no object-ID or world-normal buffers and no path sandbox.
  - `native_pick_object` returned only `entity_id` (no world position, normal, depth, or material) and did not reject out-of-bounds pixels.
  - `query_screen`, `compare_image`, `capture_buffers`, `playtest_run`, and `playtest_replay` did not exist.

---

## Tool Reference

Every tool enforces strict Draft-07 JSON Schema validation (`additionalProperties: false`) and returns actionable errors naming the failing field, expected type/range, and a working JSON example. Project root discovery requires `AETHER_PROJECT_ROOT` or a workspace marker (`Cargo.toml` / `.git`) and fails when none is found (no compile-time fallback). Read paths are sandboxed inside the project root; all write paths are strictly sandboxed under `evidence/agent/eyes/` with extension enforcement (`.png` on `capture_frame.path` and `compare_image.heatmap_path`; `.json` on `playtest_run.record_path`), rejecting relative `..` escapes, absolute paths outside the sandbox, UNC/device paths, and symlinks on any path segment.

### 1. `capture_frame`

Render the current scene from a named scene camera entity, `"active"`, or an explicit camera object to a PNG at the requested resolution without mutating the live viewport camera. Secondary custom-resolution captures mirror the live renderer state (`snapshot_default_ground`, clear color, visbuffer, tone map, exposure, IBL, post-processing, atmosphere, HDR environment, fog volumes, decals). Optional `inline_thumbnail: true` returns a downscaled base64 PNG thumbnail (capped at `131,072` bytes) for remote MCP clients.

**Example call:**
```json
{
  "tool": "capture_frame",
  "args": {
    "camera": "active",
    "width": 640,
    "height": 360,
    "frames": 1,
    "inline_thumbnail": true,
    "thumbnail_max_dim": 128,
    "path": "evidence/agent/eyes/2026-12-04/lantern_640x360.png"
  }
}
```

- **Key outputs**: `path`, `width`, `height`, `png_bytes`, `sha256`, `frame_ms`, `gpu_frame_ms`, `frames_rendered`, `gpu`, `camera_used`, and optional `thumbnail` (`mime_type`, `width`, `height`, `png_bytes`, `max_bytes_cap`, `base64`).
- **Limits**: `width` and `height` in `1..=4096` (`width * height <= 16,777,216`); `frames` in `1..=64`; `thumbnail_max_dim` in `16..=512` (auto-downscaled to `<= 131,072` PNG bytes); requires GPU backend (`RenderBackend::Wgpu`); `path` must stay under `evidence/agent/eyes/` and end with `.png`.
- **Measured cost**:
  - Same resolution (`640x360`, `Lantern.glb`, with `128x72` inline thumbnail `2,772` PNG bytes): **58.72 ms** engine (`gpu_frame_ms = 0.28 ms`), **176.77 ms** end-to-end HTTP.
  - Custom resolution (`320x180`, first-call offscreen renderer init): **1045.58 ms** engine, **1147.71 ms** HTTP (cached for subsequent calls at the same resolution).

---

### 2. `capture_buffers`

Render GPU depth (`Depth32Float` linearized to metres), 64-bit object-ID (`Rg32Uint`), and world-normal (`Rgba32Float`) buffers in a single MRT render pass for the same view, including `greybox_brushes` geometry. Entities whose mesh is missing from the mesh cache are NOT replaced with a fallback cube; they are reported in `unrendered_entities`. The cached G-buffer is shared via `Arc`.

**Example call:**
```json
{
  "tool": "capture_buffers",
  "args": {
    "camera": "active",
    "width": 640,
    "height": 360,
    "out_dir": "evidence/agent/eyes/2026-12-04/buffers_lantern",
    "buffers": ["depth", "object_id", "world_normal"]
  }
}
```

- **Key outputs**: `width`, `height`, `frame_ms`, `gpu`, `visible_entity_count`, `unrendered_entities[]`, `camera_used`, `buffers.depth` (`path`, `raw_path` `.f32`, `sha256`, `min_m`, `max_m`, `mean_m`, `valid_pixels`), `buffers.object_id` (`path`, `raw_path` `.u64`, `sha256`, `unique_entities`, `legend`), `buffers.world_normal` (`path`, `sha256`).
- **Limits**: `width` and `height` in `1..=2048` (`width * height <= 4,194,304`); `prefix` cannot contain path separators; `out_dir` must stay under `evidence/agent/eyes/`; requires GPU backend.
- **Measured cost**: `640x360` (`Lantern.glb`): **29.76 ms** GPU pass + readback, **158.40 ms** end-to-end HTTP (includes encoding 3 PNGs + writing raw `.f32` and `.u64`).
- **Beauty-vs-ID parity**: `native_640x360_iou = 1.0`, `custom_secondary_320x180_iou = 1.0`, shifted-camera negative control `iou = 0.1227`.

---

### 3. `query_screen`

Return every entity visible in the view with exact pixel count, inclusive pixel bounding box `bbox_px`, normalized bounding box `bbox_norm`, screen coverage percentage `coverage_pct`, and depth range, computed directly by scanning the GPU `object_id` buffer (never guessed from transforms; occluded objects report 0 pixels and are omitted).

**Example call:**
```json
{
  "tool": "query_screen",
  "args": {
    "camera": "active",
    "width": 640,
    "height": 360,
    "min_coverage_pct": 0.0
  }
}
```

- **Key outputs**: `source` (`"gpu_object_id_buffer"`), `width`, `height`, `total_pixels`, `visible_count`, `background_pixels`, `background_coverage_pct`, `frame_ms`, `gpu`, `unrendered_entities[]`, `entities[]` (`entity_id`, `runtime_id`, `name`, `tags`, `material`, `pixel_count`, `coverage_pct`, `bbox_px`, `bbox_size_px`, `bbox_norm`, `min_depth_m`, `max_depth_m`, `mean_depth_m`).
- **Limits**: `width` and `height` in `1..=2048`; `min_coverage_pct` in `0.0..=100.0`; requires GPU backend.
- **Measured cost**: `640x360` (`Lantern.glb`): **94.18 ms** HTTP (reuses `Arc`-cached GPU G-buffer when `(scene_revision, scene_hash, greybox_sig, camera, width, height)` matches).
- **Analytic ground truth**: `front_box` max bbox error `1.20 px`, coverage error `0.0541%`; `side_box` max bbox error `0.89 px`; `hidden_box` analytically projects inside `front_box` and is omitted (`hidden_in_query_screen = false`).

---

### 4. `pick`

Pick pixel `(x, y)` from the GPU G-buffer and return the hit entity, unprojected 3D world position, unit world normal, metric depth, NDC depth, and structured material properties (`id`, `name`, `preset`, `shader_model`, `base_color`, `metallic`, `roughness`, `emissive`).

**Example call:**
```json
{
  "tool": "pick",
  "args": {
    "x": 320,
    "y": 180,
    "camera": "active",
    "width": 640,
    "height": 360
  }
}
```

- **Key outputs**: `hit`, `x`, `y`, `entity_id`, `runtime_id`, `entity_name`, `tags`, `world_position`, `world_normal`, `depth_m`, `ndc_depth`, `material`, `unrendered_entities[]`, `frame_ms`, `gpu`. Returns `hit: false` and `null` fields on sky/background.
- **Limits**: `width` and `height` in `1..=2048`; `0 <= x < width`, `0 <= y < height` (negative or out-of-bounds coordinates return an actionable error); requires GPU backend.
- **Measured cost**: `640x360`: **83.30 ms** HTTP (hit), **68.40 ms** HTTP (sky miss).

---

### 5. `compare_image`

Compare a captured image against a reference image (PNG/WebP/HDR/EXR), returning Wang et al. windowed luminance SSIM, PSNR, MAE, RMSE, changed-pixel percentage, a perceptual difference heat map PNG, and the top-K highest-difference grid regions.

**Example call:**
```json
{
  "tool": "compare_image",
  "args": {
    "captured_path": "evidence/agent/eyes/2026-12-04/compare_moved.png",
    "reference_path": "evidence/agent/eyes/2026-12-04/compare_ref.png",
    "heatmap_path": "evidence/agent/eyes/2026-12-04/compare_heatmap_moved.png",
    "grid_cols": 8,
    "grid_rows": 8,
    "top_k": 5
  }
}
```

- **Key outputs**: `ssim`, `psnr_db`, `mae`, `rmse`, `max_abs_diff`, `changed_pixel_pct`, `mean_delta_e` (mean CIE76 ΔE over sRGB pixels), `p99_abs_diff` (99th-percentile per-pixel max channel difference, 0–255), `width`, `height`, `heatmap_path`, `heatmap_sha256`, `top_regions[]` (`rank`, `grid_cell`, `bbox_px`, `bbox_norm`, `mean_diff`, `max_diff`, `changed_pixel_pct`, `local_ssim`), `elapsed_ms`.
- **Limits**: Read paths must stay inside the project folder; `heatmap_path` must stay under `evidence/agent/eyes/` and end with `.png`; dimension mismatches return an error unless `resize_to_reference: true`; `grid_cols`, `grid_rows`, `top_k` in `1..=64`.
- **Measured cost**: `640x360`: **87.57 ms** (differing images), **82.28 ms** (identical images).

---

### 6. `playtest_run`

Headless, deterministic fixed-timestep playtest simulation. Loads a scene (`"current"`, bundled scene name like `"agent_demo"`, or a project-relative `.aether`/`.json` scene file), applies a scripted input timeline for `ticks` fixed-length steps of `dt` seconds with real AABB solid-obstacle collision resolution, hazards, pickups, triggers, and goal checks, evaluates assertions, and returns per-assertion pass/fail, canonical SHA-256 `world_hash`, per-tick `frame_time_stats`, `memory_stats`, and a serializable `recording`. (Ownership of `crates/aether-core/src/playtest.rs` and `crates/aether-host/src/agent_playtest.rs` transitioned to `ag/oneworld` for real `sim_step` integration.)

**Example call:**
```json
{
  "tool": "playtest_run",
  "args": {
    "scene": "public/scenes/agent_demo.json",
    "ticks": 180,
    "dt": 0.016666668,
    "seed": 42,
    "inputs": [
      { "start_tick": 0, "end_tick": 180, "keys": ["KeyW"], "yaw_deg": 0.0 }
    ],
    "assertions": [
      { "kind": "entity_exists", "entity": "goal_orb", "expected": true },
      { "kind": "position_in_bounds", "entity": "player_start", "min": [-2.0, -0.5, -10.0], "max": [2.0, 2.0, -6.0] },
      { "kind": "health", "entity": "player_start", "op": "eq", "value": 100.0 },
      { "kind": "event_fired", "event": "goal_reached", "expected": true, "min_count": 1 },
      { "kind": "outcome", "expected": "won" }
    ],
    "record_path": "evidence/agent/eyes/2026-12-04/orb_rush_recording.json"
  }
}
```

- **Assertion kinds**: `entity_exists`, `position_in_bounds`, `health` (`eq|ne|gt|gte|lt|lte`), `event_fired`, `outcome` (`playing|won|lost`).
- **Key outputs**: `passed`, `outcome`, `world_hash`, `assertions[]`, `events[]`, `final_entities[]`, `frame_time_stats`, `memory_stats` (`sim_state_bytes`, `entity_count`, `event_count`, `tick_hash_bytes`, `process_working_set_bytes`), `record_path`, `recording`.
- **Limits**: `ticks` in `1..=100000`; `dt` in `(0.0, 0.5]`; `goal_radius` in `0.05..=100.0`; `player_speed` in `0.0..=200.0`; `scene` must stay inside the project folder; `record_path` must stay under `evidence/agent/eyes/` and end with `.json`.
- **Measured cost**: 180 ticks (`agent_demo.json`): **5.10 ms** total simulation, **13.40 ms** HTTP. Determinism verified: 10 runs -> 1 unique hash (`05b26963ef30e3499880f1b62ce84ff864717c81f07b21eb2d518842ddc294c4`). Unbroken control run on `boot_playable("orb rush")` + `"scene": "current"` passes (`outcome = "won"`) before both broken-scene tests fail.

---

### 7. `playtest_replay`

Re-run a recorded playtest deterministically from `recording_path` or inline `recording` (with optional `scene_override`) and confirm every tick hash matches, or report the exact first tick where the simulation diverges.

**Example call:**
```json
{
  "tool": "playtest_replay",
  "args": {
    "recording_path": "evidence/agent/eyes/2026-12-04/orb_rush_recording.json"
  }
}
```

- **Key outputs**: `matched`, `diverged_tick`, `expected_tick_hash`, `actual_tick_hash`, `expected_world_hash`, `actual_world_hash`, `ticks_verified`, `total_ticks`, `frame_time_stats`, `detail`.
- **Limits**: Must provide `recording_path` (inside project folder) or inline `recording` object.
- **Measured cost**: 180 ticks: **4.85 ms** simulation (`p50 = 0.026 ms/tick`), **23.70 ms** HTTP.

---

## Registration Footprint in Existing Files

No lines were modified in `crates/aether-agent/src/catalog.rs`, `crates/aether-agent/src/dispatch.rs`, or `crates/aether-render/`.

- `crates/aether-core/src/lib.rs`: `+1` line (`pub mod playtest;`)
- `crates/aether-host/src/lib.rs`: `+2` lines (`pub mod agent_eyes;`, `pub mod agent_playtest;`)
- `crates/aether-host/src/mcp_schemas.rs`: `+4` lines (`register_eyes_and_proof_schemas(&mut push);` and `format_eyes_validation_error` hook)
- `crates/aether-host/src/app.rs`: `eyes` field + init, 7 match arms in `call_validated`, 7 names in `native_list_tools`, `greybox_brushes_pub`, and `sync_secondary_renderer_pub` live state mirroring
- `crates/aether-host/src/unified_bridge.rs`: `pub(crate)` read-only `collect_eyes_draws` (with `unrendered` reporting and `greybox_brushes` rasterization) and `entity_material_info` helpers
