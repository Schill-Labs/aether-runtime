# Aether VFX Authoring Format, Preset Library & Validation (`aether.vfx.v1`)

`crates/aether-vfx` defines Aether's versioned, GPU-friendly particle/VFX authoring format, coded validator (`AE-VFX-*` via `aether-diag`), zero-dependency GPU bridge to `aether-render`, deterministic CPU reference simulator (for CI verification and headless thumbnails), and 26 AAA preset assets under `presets/vfx/`.

> **Scope note:** GPU compute execution remains in `crates/aether-render` (`gpu_particles.rs`, `gpu_particles.wgsl`, `particles.rs`). `aether-vfx` stays pure Rust (`aether-diag`, `serde`, `serde_json` only) so cook pipelines, editors, agents, and unit tests can load, migrate, validate, and deterministically simulate VFX assets without initializing a GPU.

---

## 1. Architecture & Mapping to `aether-render`

Rather than duplicating `aether-render`'s particle pipelines, `aether-vfx::bridge` provides field-for-field and `#[repr(C)]` layout-compatible mirrors so `aether-render` can consume `aether-vfx` directly without circular dependencies:

| `aether-vfx` type / helper | Maps to in `crates/aether-render` | Purpose |
|---|---|---|
| `bridge::GpuParticleBridgeConfig` + `compile_gpu_particle_config` | `gpu_particles::GpuParticleConfig` & `niagara_vfx::VfxSystem::to_gpu_particle_config` | Compiles primary or per-emitter staged graphs into live GPU compute configs (clamped to `MAX_GPU_PARTICLES = 262_144`). |
| `bridge::GpuParticleStateLayout` (32 B, `#[repr(C)]`) | `gpu_particles.wgsl::ParticleState` (`pos_age`, `vel_life`) | Exact SSBO state layout for compute dispatch. |
| `bridge::CpuBillboardBridge` (32 B, `#[repr(C)]`) | `particles::ParticleGpu` (`pos_size`, `color_alpha`, cap `4_096`) | Instanced additive/alpha billboard upload from CPU reference sim. |
| `bridge::CpuStreakBridge` (48 B, `#[repr(C)]`) | `particles::ParticleStreakGpu` (`start_width`, `end_sharpness`, `color_alpha`, cap `8_192`) | Velocity-aligned streaks & ribbon trail segments. |
| `bridge::LegacyEmitterBridge` + `compile_legacy_emitter` | `particles::ParticleEmitter` | Backwards bridge for lightweight CPU billboard scenes. |
| `FloatCurve::bake_lut` / `ColorGradient::bake_lut` | 1D GPU curve/gradient LUT textures/SSBOs | Pre-bakes piecewise curves and HDR color gradients for branchless GPU evaluation. |

### GPU-Friendly Memory Layout

Every emitter budgets `GPU_PARTICLE_STRIDE_BYTES = 64` bytes per live particle (four 16-byte `vec4<f32>` streams aligned to 64-byte GPU cache lines):
1. `pos_age: vec4<f32>` (`xyz` position, `w` age)
2. `vel_life: vec4<f32>` (`xyz` velocity, `w` lifetime)
3. `color: vec4<f32>` (linear HDR RGBA)
4. `size_rot_angvel_mass: vec4<f32>` (size, roll angle, angular velocity, mass)

Ribbons add `max_particles * max_segments * 16` bytes for trail ring buffers, plus 256 bytes of indirect/uniform metadata per emitter and 64-sample curve/gradient LUTs. `estimate_gpu_memory_bytes(&asset)` computes this deterministically for budget validation.

---

## 2. File Format (`aether.vfx.v1`), Schema & Upgrade Path

- **Canonical JSON Schema (Draft 2020-12):** [`docs/vfx/vfx.schema.json`](./vfx.schema.json) (also embedded via `aether_vfx::json_schema_v1()`).
- **File extension & location:** `presets/vfx/<id>.vfx.json` (following Aether's `presets/import/*.json` convention).
- **Header & upgrade trail:**
  ```json
  {
    "schema": "aether.vfx.v1",
    "version": 1,
    "upgrade_path": {
      "authored_version": 1,
      "min_reader_version": 1,
      "migrations_applied": []
    }
  }
  ```
- **Automatic `v0 -> v1` migration:** Loading legacy `aether.vfx.v0` documents (flat `emitters[].modules` lists matching the earlier `niagara_vfx.rs` schema) automatically partitions modules into explicit `spawn` / `init` / `update` / `render` stages, records `"v0_to_v1_staged_modules"` in `upgrade_path.migrations_applied`, sets `authored_version: 0`, and emits an `Info` diagnostic (`AE-VFX-0002`, `report.ok == true`). Future versions (`version > 1`) fail cleanly with `AE-VFX-0003`.

### Four-Stage Execution Pipeline

Each emitter (`EmitterDef`) runs four strictly ordered stages:

1. **`stages.spawn`** — `rate`, `rate_curve`, `burst` (bounded `cycles >= 1`, `interval_sec`, `probability`), `on_event` (sub-emitter event consumer).
2. **`stages.init`** — initializes attributes from `shape` (`point`, `sphere`, `cone`, `box`, `mesh_surface`) plus `position_offset`, `initial_velocity` (`range` / `radial` / `cone`), `initial_color` (linear HDR RGBA), `initial_size`, `initial_rotation`, `initial_age`, `mass`.
3. **`stages.update`** — per-frame forces (`gravity`, `drag`, `curl_noise`, `vortex`, `attractor` with optional `kill_radius`, `wind` with sinusoidal gusts), over-life curves/gradients (`color_over_life`, `size_over_life`, `alpha_over_life`, `velocity_scale_over_life`, `rotation_rate_over_life`), collisions (`plane_collision`, abstract `depth_buffer_collision`), and sub-emitter `emit_event` (`on_spawn`, `on_death`, `on_collision`, `on_age`).
4. **`stages.render`** — `sprite` (camera-facing, velocity-aligned, or axis-locked; flipbook Sub-UV atlas; soft particles; `additive` / `alpha` / `premultiplied_alpha`; sort mode), `mesh` (instanced 3D geometry), `ribbon` (history trails with width curve & tessellation), and `point_light`.

---

## 3. AAA Engine Practices Adopted

The format and validation rules synthesize shipping production patterns across major AAA engines:

- **Unreal Engine (Niagara):** Strict 4-stage lifecycle (`Spawn` / `Init` / `Update` / `Render`), explicit `sim_target` (`gpu_compute` vs `cpu_reference` for >64 vs tiny gameplay/light emitters), fixed AABB `bounds` for zero-readback GPU frustum culling, distance-scaled `lod.levels` with hysteresis bands (`hysteresis_m`) to stop boundary popping, and tier-wide spawn multipliers (`PlatformTier::limits().default_spawn_scale`, analogous to `r.EmitterSpawnRateScale` / Niagara Effect Types).
- **Unity (VFX Graph):** Decoupled data-driven JSON authoring with explicit context stages, divergence-free analytic 3D curl noise (`curl_noise`) to create fluid-like billowing smoke/fire without full Eulerian grids, and curve/gradient baking into 1D lookup tables (`bake_lut`) so GPU shaders sample curves branchlessly.
- **EA Frostbite VFX:** Premultiplied alpha (`premultiplied_alpha`) combining incandescent blackbody fire and dark soot in a single draw call (halving overdraw and state switches), paired with hard per-tier GPU memory and overdraw budgets enforced at author/cook time.
- **Guerrilla Games (Decima Engine):** Structure-of-Arrays (SoA) attribute streams for cache-coherent simulation updates and unified distance + frustum + occlusion culling (`CullingPolicy`) so large ambient weather and foliage systems idle at zero cost off-screen.
- **id Software (id Tech / Doom Eternal):** Hard simultaneous particle caps (`max_particles`, `lod.max_particles_total`), unsorted `Additive` combat sparks/muzzle flashes (`sort_mode: "none"`) to eliminate transparent sorting overhead during intense firefights, and bounded frame event caps (`max_events_per_frame`).
- **Godot 4 (`GPUParticles3D`):** Unified attractor, velocity-aligned streak/ribbon trail, and abstract depth-buffer collision descriptors (`depth_buffer_collision` with slab `thickness_m`) so shaders and CPU reference sims share one data contract.
- **O3DE / PopcornFX:** Engine-decoupled pure-CPU reference simulator with explicit master seed (`VfxAsset::seed`) + per-emitter salt (`seed_offset`) + `FixedTimestep` mode, enabling deterministic regression hashes, automated CI budget verification, and headless thumbnail rendering across platforms.

---

## 4. Authoring Guidelines & Platform-Tier Budgets

VFX performance fails first on **fill-rate (overdraw)**, second on **draw calls / sorting**, and third on **compute / memory bandwidth**. Target a **1.0–2.0 ms** total VFX frame slice (out of 16.6 ms at 60 FPS).

### Scene-Wide & Per-Effect Platform Tier Budgets

| Platform Tier | Target FPS | Scene Total Active Particles | Per-Effect Hard Cap (`aether-vfx` enforced) | Max Local Overdraw Layers | Per-Effect GPU Memory Cap | Per-Effect Max Draw Calls | Max Flipbook Atlas Size | Global Spawn Scale |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| **Mobile** (Mid-range / Handheld) | 30 / 60 | 1,000 – 5,000 | **2,048** | **4.0x** | **512 KiB** | **4** | 256×256 – 512×512 | `0.40×` |
| **Console** (PS5 / XSX / Mid PC) | 60 | 50,000 – 150,000 | **32,768** | **12.0x** | **8 MiB** | **8** | 1024×1024 | `0.75×` |
| **PC** (High-End / Enthusiast) | 60 – 120+ | 250,000+ | **262,144** | **20.0x** | **32 MiB** | **16** | 2048×2048 | `1.00×` |

> Exceeding any per-effect cap triggers coded validation error **`AE-VFX-0202`** (`VFX_BUDGET_EXCEEDED`).

### Overdraw & Fill-Rate Rules

1. **Large translucent quads kill GPU fill-rate faster than high particle counts.** For fog, mist, and billowing smoke (`fog_wisps`, `smoke_plume`), keep particle counts low (16–120), pack animations into 4×4 or 8×8 KTX2 flipbooks with frame blending, and ALWAYS enable `soft_particles` (`fade_distance_m >= 0.25m`, up to `1.25m` for fog banks) to eliminate hard depth intersections.
2. **Prefer `premultiplied_alpha` for fire + smoke combos.** One premultiplied emitter transitions seamlessly from bright HDR flame (`rgb > 1.0`, low alpha) to dark opaque soot (`rgb < 0.2`, high alpha) in one draw call.
3. **Leave `sort_mode: "none"` for `additive` emitters.** Additive blending is commutative; sorting wastes GPU radix-sort passes for zero visual benefit. Reserve `back_to_front` for `alpha` and `premultiplied_alpha` volumes.
4. **Use `mesh` particles over sprites for debris and foliage.** Low-poly rock chips (`impact_sparks_stone`), concrete debris (`explosion_large`), and falling leaves (`leaves_falling`) avoid transparent quad overdraw and can cast grounded shadows.
5. **Always author a 3-tier distance LOD ladder with hysteresis.**
   - **LOD 0 (0–30% max distance):** `1.0×` spawn/cap, collisions & sub-emitters enabled.
   - **LOD 1 (30–65% max distance):** `0.55×` spawn, `0.60×` cap, collisions disabled (`disable_collision: true`).
   - **LOD 2 (65–100% max distance):** `0.25×` spawn, `0.30×` cap, sub-emitters disabled (`disable_sub_emitters: true`), mesh-to-sprite fallback (`force_sprite_fallback: true`).
   - **Beyond `culling.max_distance_m`:** Completely culled (zero compute, zero draw calls).
   - Set `hysteresis_m` to 3–6% of cull distance (minimum `1.5m`) to prevent LOD popping.
6. **Sub-emitter safety:** Every `emit_event` must specify `max_events_per_frame >= 1`, every `on_event` consumer must match a real producer, and cyclic event chains (`A -> B -> A`) are forbidden (`AE-VFX-0204`).
7. **Content & accessibility compliance:** Any gore/blood preset MUST set `content_flags.gore = true`, `content_flags.toggleable = true`, and provide a non-gore `fallback_preset` (e.g. `blood_spurt` falls back to `impact_sparks_flesh`). High-luminance bursts (`muzzle_flash`, `explosion_*`, `magic_hit`, `lightning`) must set `content_flags.flashing_lights = true`.

---

## 5. Coded Diagnostics (`AE-VFX-*`)

Registered in `crates/aether-diag/src/codes.rs` (`VFX_CODES`) and exported to `docs/diag/codes.json`:

| Code | Severity | Auto-Fix Hint | Meaning |
|---|---|---|---|
| `AE-VFX-0001` | Error | `fix_vfx_json` | Malformed JSON or mismatched `schema` header. |
| `AE-VFX-0002` | Info | — | Legacy `aether.vfx.v0` asset was automatically migrated to `v1`. |
| `AE-VFX-0003` | Error | `upgrade_vfx_schema` | Asset `version` is newer than this loader supports. |
| `AE-VFX-0101` | Error | `sanitize_vfx_numbers` | Parameter contains `NaN` or `±Infinity`. |
| `AE-VFX-0102` | Error | `repair_vfx_curve` (auto) | Empty curve/gradient, `t` outside `[0, 1]`, unsorted keys, negative non-negative curve/RGB, or alpha outside `[0, 1]`. |
| `AE-VFX-0103` | Error | `repair_vfx_range` (auto) | Inverted `min > max`, non-positive duration/lifetime/size/mass, negative drag/gust, or non-toggleable gore. |
| `AE-VFX-0104` | Error | `repair_vfx_shape` | Invalid shape radius/extents/cone angle, zero-length axis/normal, or empty `mesh_surface` path. |
| `AE-VFX-0201` | Error | `cap_vfx_spawn` | `max_particles == 0` or `> 262_144`, empty spawn stage, negative/runaway spawn rate, or infinite burst (`cycles == 0` / zero interval). |
| `AE-VFX-0202` | Error | `reduce_vfx_budget` | Exceeds `lod.max_particles_total` or target `PlatformTier` particle, overdraw, GPU memory, or draw-call cap. |
| `AE-VFX-0203` | Error | `repair_vfx_lod` (auto) | Unsorted LOD distances, negative hysteresis, out-of-range scales, or non-monotone distance scaling. |
| `AE-VFX-0204` | Error | `repair_vfx_event` | Empty event name, unknown event consumer, `max_events_per_frame == 0`, or cyclic sub-emitter graph. |
| `AE-VFX-0301` | Error | `repair_vfx_renderer` | Missing render module or invalid flipbook/ribbon/mesh/soft-particle/point-light params. |
| `AE-VFX-0302` | Warning | `restore_vfx_texture` | Missing texture/mesh file under `asset_root`, empty asset string, or flipbook without a texture. (`report.ok` stays `true`.) |
| `AE-VFX-0303` | Warning | `reduce_vfx_overdraw` | Large alpha-blended sprite emitter lacks `soft_particles`. (`report.ok` stays `true`.) |
| `AE-VFX-0401` | Error | `add_vfx_emitter` | Empty system `id`, empty `emitters` array, or duplicate emitter IDs. |

---

## 6. Preset Library (`presets/vfx/*.vfx.json`)

All **26 presets** load, round-trip cleanly, pass `validate_asset` against their target tier, and carry CPU-simulation-calibrated budgets:

| Preset ID | Category | Target Tier | Peak Particles | Cap | GPU Mem (B) | Draw Calls | Key Techniques |
|---|---|---|---:|---:|---:|---:|---|
| `muzzle_flash` | Combat | Mobile | 69 | 128 | 11,648 | 3 | Star flipbook, velocity cone sparks, premult gunsmoke, flash light |
| `impact_sparks_metal` | Combat | Mobile | 89 | 256 | 19,712 | 3 | Velocity streaks, plane bounce collision, `metal_bounce` sub-emitter |
| `impact_sparks_stone` | Combat | Mobile | 70 | 160 | 11,264 | 3 | Instanced `rock_chip.glb` mesh debris, soft alpha dust flipbook, flint sparks |
| `impact_sparks_flesh` | Combat | Mobile | 58 | 128 | 10,112 | 3 | Premult kinetic mist, cloth fibers, non-gore fallback for `blood_spurt` |
| `explosion_small` | Destruction | Console | 248 | 512 | 28,928 | 4 | Premult 8×8 fireball, axis-locked shockwave ring, bouncing embers, curl soot |
| `explosion_large` | Destruction | Console | 535 | 2,048 | 59,136 | 6 | Hero blast, `concrete_chunk.glb` debris, `debris_impact` smoke sub-emitter, mushroom plume |
| `smoke_plume` | FireSmoke | Mobile | 123 | 220 | 14,848 | 2 | Buoyant premult + alpha 8×8 flipbooks, wind gusts, curl noise, soft particles |
| `fire` | FireSmoke | Mobile | 125 | 320 | 22,784 | 3 | Layered HDR 8×8 flames, blue base core, curl embers, flickering point light |
| `torch` | FireSmoke | Mobile | 50 | 128 | 11,904 | 3 | Tight world-space flame cone, thin smoke wisp, sparse sparks, warm light |
| `campfire` | FireSmoke | Console | 293 | 640 | 39,680 | 4 | Glowing coal bed, layered flames, wind+curl embers with floor bounce, wood smoke |
| `embers` | FireSmoke | Mobile | 286 | 384 | 25,856 | 2 | Box-volume wind+curl drifting embers, depth-buffer collision, warm glow motes |
| `rain` | Weather | Console | 2,372 | 4,096 | 248,576 | 2 | Box rain streaks, `depth_buffer_collision`, `rain_impact` axis-locked splash rings |
| `snow` | Weather | Console | 1,757 | 2,048 | 120,320 | 2 | Near/far rotating snowflakes, high drag, curl + gusting wind, depth kill |
| `dust_motes` | Ambient | Mobile | 121 | 180 | 11,520 | 1 | Slow curl-drifting sunbeam motes, twinkling alpha gradient |
| `fog_wisps` | Ambient | Mobile | 44 | 48 | 5,888 | 2 | Low-count large puffs with `1.25–1.4m` soft-particle fade to bound overdraw |
| `magic_cast` | Magic | Mobile | 116 | 256 | 22,912 | 3 | Axis-locked rune ring, vortex+curl `ribbon` spirals, radial HDR sparks |
| `magic_charge` | Magic | Mobile | 118 | 256 | 21,760 | 3 | Sphere-surface inward `attractor` (`kill_radius: 0.12`), vortex ribbons, pulsing core |
| `magic_hit` | Magic | Console | 187 | 384 | 23,936 | 4 | High-HDR flash, shockwave ring, `OnDeath` `arcane_crackle` sub-emitter sparks |
| `heal` | Magic | Mobile | 111 | 240 | 23,680 | 3 | Rising emerald-gold vortex ribbons, twinkling motes, repeating ground rings |
| `shield` | Magic | Console | 138 | 320 | 25,600 | 3 | `mesh_surface` (`hex_dome.glb`) ripples, edge vortex ribbons, barrier shimmer |
| `portal` | Magic | Console | 262 | 512 | 49,536 | 3 | Swirling 8×8 event horizon, vortex+attractor ring ribbons, dimensional sparks |
| `lightning` | Magic | Mobile | 155 | 220 | 23,808 | 3 | High-HDR curl-jagged `ribbon` bolt, flicker alpha curve, `bolt_strike` sparks |
| `blood_spurt` | Gore | Mobile | 64 | 220 | 17,152 | 3 | **Toggleable gore** (`fallback: impact_sparks_flesh`), arterial droplets, `blood_splat` sub-emitter |
| `water_splash` | Liquid | Mobile | 113 | 240 | 16,640 | 3 | Upward cone crown droplets, soft foam spray flipbook, multi-cycle surface ripples |
| `footstep_dust` | Nature | Mobile | 23 | 48 | 5,376 | 2 | Ultra-lean radial ground puff + bouncing gravel motes |
| `leaves_falling` | Nature | Mobile | 138 | 180 | 12,544 | 2 | Instanced `leaf_card.glb` meshes with curl flutter, wind gusts, ground settle |

---

## 7. Rust API Quickstart

```rust
use aether_vfx::{
    compile_gpu_particle_config, load_from_file, simulate_asset, validate_asset,
    PlatformTier, SimConfig, ValidateOptions, VfxSimulator,
};
use std::path::Path;

// 1. Load (and auto-upgrade v0 -> v1 if needed)
let loaded = load_from_file(Path::new("presets/vfx/campfire.vfx.json"));
let asset = loaded.asset.expect("valid JSON");

// 2. Validate against target platform tier (missing textures warn via AE-VFX-0302)
let report = validate_asset(
    &asset,
    &ValidateOptions {
        asset_root: Some(Path::new(".").to_path_buf()),
        platform_tier: Some(PlatformTier::Console),
        ..ValidateOptions::default()
    },
);
assert!(report.ok);

// 3. Deterministic CPU reference simulation + headless thumbnail
let summary = simulate_asset(&asset, 60);
println!("peak={} hash={:016x}", summary.peak_particles, summary.determinism_hash);

let mut sim = VfxSimulator::new(asset.clone(), SimConfig::default());
sim.run_frames(30);
let thumb = sim.render_thumbnail(64, 64);
assert!(thumb.non_empty_pixels > 0);

// 4. Bridge to aether-render's GpuParticleConfig
let gpu_cfg = compile_gpu_particle_config(&asset);
assert!(gpu_cfg.count >= 1);
```

---

## 8. Known Limits & Follow-Ups

- **GPU execution:** `aether-vfx` compiles configs/layouts for `aether-render` (`bridge.rs`), but executing full multi-emitter staged graphs, ribbons, mesh particles, and GPU event rings in WGSL compute shaders lives in `aether-render` (out of scope for this crate).
- **CPU `MeshSurface` proxy:** Without an attached runtime triangle buffer, the headless CPU simulator samples a deterministic unit octahedron so tests stay self-contained without mesh I/O.
- **CPU `DepthBufferCollision`:** Uses `fallback_floor_y` during headless simulation; GPU depth-buffer testing uses the live scene depth pyramid at runtime.
- **Logical preset asset paths:** Texture (`textures/vfx/*.ktx2`) and mesh (`meshes/vfx/*.glb`) paths in `presets/vfx/` are canonical authoring targets; when validated against a workspace without cooked VFX atlases yet, they emit non-blocking `AE-VFX-0302` warnings (`report.ok == true`).
