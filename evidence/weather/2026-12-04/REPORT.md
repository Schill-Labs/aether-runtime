# X1 Weather System Evidence (`2026-12-04`)

Captured from the shipped `aether-player` binary on **NVIDIA GeForce RTX 5060 Ti** (Vulkan backend) running `scenes/weather_lab.aether` with `assets/weather/example_fronts.json`.

Command:
```powershell
.\target\debug\aether-player.exe `
  --scene scenes/weather_lab.aether `
  --weather-defs assets/weather/example_fronts.json `
  --weather-capture-dir evidence/weather/2026-12-04 `
  --width 1280 --height 720
```

## 1. 1920x1080 Froxel Volumetric Fog GPU Timings (160x90x128 Grid)

Measured with hardware `wgpu::QuerySet` GPU timestamps (`Renderer::profile_froxel_fog_ms(16)` median across 16 frames after GPU boost-clock warmup on RTX 5060 Ti). Dedicated machine-readable artifact: `evidence/weather/2026-12-04/froxel_benchmark.json`.

| Workload (1920x1080) | Inject (ms) | Integrate (ms) | Composite (ms) | Total (ms) | Source |
|---|---:|---:|---:|---:|---|
| 1 active `heavy_storm` front + 1 spot (`aether-player`) | 0.059 | 0.031 | 0.032 | **0.122** | `froxel_benchmark.json` / `result.json` |
| 4 overlapping fronts + 8 spot lights (`aether-player`) | 0.138 | 0.031 | 0.032 | **0.201** | `froxel_benchmark.json` / `result.json` |
| 1 active front + 1 spot flashlight (`weather_gpu`) | 0.060 | 0.031 | 0.031 | **0.122** | `crates/aether-render/tests/weather_gpu.rs` |
| 4 overlapping fronts + 8 spot lights (`weather_gpu`) | 0.140 | 0.031 | 0.031 | **0.202** | `crates/aether-render/tests/weather_gpu.rs` |

*(Both workloads are warmed up before timing, monotonic with workload complexity, and well under 0.25 ms at 1920x1080.)*

## 2. Froxel Extinction Parity vs `visibility_between`, Roof Occlusion & Lighting (`weather_gpu`)

In `froxel_fog_matches_visibility_between_at_40m_60m_200m`, pixels are sampled strictly inside each panel (`124..154` and `166..196`, `y = 76..104`), sRGB-decoded to linear light per pixel before averaging, and compared directly against `RegionalWeatherSim::visibility_between`.

| Check | Measured | Model / Baseline | Delta / Ratio |
|---|---:|---:|---|
| 40 m marker contrast transmittance (`40 m` front) | `0.1018` | `0.10000` (`RegionalWeatherSim::visibility_between`) | `err = 0.0018` (tol `0.020`) |
| 60 m marker contrast transmittance (`40 m` front) | `0.0294` | `0.03162` (`RegionalWeatherSim::visibility_between`) | `err = 0.0022` (tol `0.015`) |
| 200 m marker contrast transmittance (`40 m` front) | `0.0000` | `0.00001` (`RegionalWeatherSim::visibility_between`) | `err = 0.0000` (tol `0.010`) |
| Roof occlusion (cached 512x512 top-down depth map, 16,384 rain streaks) | `0.00334` under-roof luma | `0.26535` open luma | **98.7% occluded under roof** |
| Spot flashlight cone in 40 m froxel fog | `0.9994` inside cone | `0.1871` outside cone | **5.34x brighter inside beam** |
| Procedural 3D lightning bolt + sky flash | `0.1663` with bolt | `0.1020` dark baseline | `+0.0643` luma |
| Per-object material weathering (`set_entity_weathering`) | `[0.581, 0.542, 0.539]` wet+corroded | `[0.698, 0.722, 0.757]` dry | Darkened + rusty chroma shift |

## 3. Unified Fog / Gameplay / `creature_ai::VisibilityProvider` Visibility Table

Exact shared formula: $\sigma_t = \ln(10) / V$ (`can_see = transmittance > 0.10`, i.e. 90% opacity threshold).

| Distance (m) | Inside 40 m `heavy_storm` (`transmittance` / `opacity` / `can_see`) | Outside Clear 460 m (`transmittance` / `opacity` / `can_see`) |
|---:|---|---|
| 20 | `0.316` / `68.4%` / **true** | `0.905` / `9.5%` / **true** |
| 40 | `0.100` / `90.0%` / **true** (boundary) | `0.819` / `18.1%` / **true** |
| 60 | `0.032` / `96.8%` / **false** | `0.741` / `25.9%` / **true** |
| 100 | `0.003` / `99.7%` / **false** | `0.606` / `39.4%` / **true** |
| 200 | `0.00001` / `100.0%` / **false** | `0.367` / `63.3%` / **true** |

## 4. 4-Stage Capture Sequence & Reference-Compare Deltas (`clear.png` Baseline)

Scored with `tools/refcompare/refcompare.py score` on clean commit `82392e8` (`"git_dirty": false`):

| Stage | File | Visibility (m) | Wetness / Puddle | Exposed vs Sheltered Crate Wetness | FLIP vs `clear.png` | SSIM | PSNR (dB) | RefCompare Dir |
|---|---|---:|---|---|---:|---:|---:|---|
| Clear | `clear.png` | 460.0 | `0.00` / `0.00` | `0.00` vs `0.00` | `0.0000` | `1.0000` | — | baseline |
| Approach (2 fronts) | `approach.png` | 460.0 (`app=40.7%`) | `0.00` / `0.00` | `0.00` vs `0.00` | **0.1258** | 0.9769 | 20.64 | `refcompare/approach/` |
| Inside Storm | `inside_storm.png` | 40.0 (`bolts=1`) | `1.00` / `0.55` | `1.00` vs `0.00` | **0.2982** | 0.9267 | 20.90 | `refcompare/inside_storm/` |
| After Storm | `after.png` | 460.0 | `0.28` / `0.043` | `0.16` vs `0.00` | **0.0864** | 0.9978 | 33.53 | `refcompare/after/` |

Visual notes and design documentation:
- `approach.png`: smooth, organic billowing dark storm cloud wall rising above the horizon from ~1.1 km away against clear sky (positive-domain rotated 4-octave quintic fBM; zero blocky vertical steps).
- `inside_storm.png`: cloud shadow now runs in `POST_WGSL` **before** froxel fog and the distant horizon storm-wall pass fades smoothly out inside dense storm fog (`camera_visibility_m <= 60 m`), so `Marker200m` (`[192,203,214]`) matches adjacent sky (`[192,203,215]`, `max delta = 1` count — completely vanished into storm fog), `Marker60m` (`[192,201,212]`) is barely a ghost, and `Marker40m` (`[194,201,208]`) is faint; horizontal SSR stripes on the wet vertical hut walls (`y ≈ 155`, `y ≈ 362`) are fixed by keeping `out.aux.w` at `base_roughness` on vertical faces while lowering roughness on upward puddle surfaces (`n.y > 0.55`).
- Overlays after fog (intentional): camera-local precipitation streaks (within ~35 m) and high-luminance 3D lightning bolts are intentionally drawn after froxel fog so nearby rain and lightning flashes stay readable through dense storm fog.
- Region-boundary baseline note: the GPU froxel clear-air baseline (`base_visibility_m`) uses the camera's current region `clear_visibility_m`, while active fronts are evaluated per froxel world position; `RegionalWeatherSim::visibility_between` samples each ray point's own region baseline, so clear-air rays crossing between two regions with different `clear_visibility_m` values differ slightly while all intra-region and front-boundary rays match.
- Bounded runtime queues verified: `thunder_events_emitted = 1`, `damage_callback_invocations = 2114`, `damage_ring_len = 256` (capped at `PLAYER_WEATHER_LOG_CAP = 256`).
