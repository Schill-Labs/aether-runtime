# Aether Lighting & Look-Dev Standards (`aether-lookdev`)

Canonical photometric units, camera exposure maths, display tone-mapping operators, colour management, calibration stage geometry, versioned presets (`aether.lookdev.preset.v1`), and coded `AE-LKD-*` validation for the Aether engine.

All standards live in the pure-CPU crate [`crates/aether-lookdev`](../../crates/aether-lookdev/src/lib.rs) (zero GPU requirement; depends only on `aether-diag`, `serde`, and `serde_json`).

---

## 1. Photometric Lighting Units

Aether adopts real-world photometric units rather than arbitrary scalar multipliers so outdoor sun/sky rigs, interior studio fixtures, and HDRI captures compose predictably across scenes and cameras.

| Quantity | Unit | Symbol | Primary Usage | Reference Formula |
| --- | --- | --- | --- | --- |
| Illuminance | Lux | `lx` (`lm/m²`) | Directional sun/moon, sky dome diffuse irradiance | `E = I / d²` |
| Luminance | Nits | `cd/m²` | Area emitters (softboxes), sky zenith, emissives, display mastering | `L = E * rho / pi` (Lambertian) |
| Luminous flux | Lumens | `lm` | Point and spot light total output | `I_iso = Phi / (4 * pi)`, `I_spot = Phi / (2 * pi * (1 - cos(theta)))` |
| Luminous intensity | Candela | `cd` (`lm/sr`) | Point/spot intensity per steradian | `E = I / d²` |
| Exposure Value | EV100 | `EV100` | Camera metering normalized to ISO 100 | `EV100 = log2((N² / t) * (100 / ISO))` |
| Colour Temperature | Kelvin | `K` | Light & sky correlated chromaticity (`1,000..=40,000 K`) | Planckian (`<= 4000 K`) + CIE Daylight (`>= 4500 K`) |

### Reference Physical Illuminance Benchmarks

| Condition | Direct Sun / Key (lux) | Sky / Ambient (lux) | Colour Temp (K) | Typical `EV100` |
| --- | ---: | ---: | ---: | ---: |
| Clear Solar Noon (`68°`) | `105,000` | `22,000` | `5,700` / `10,000` | `~15.0` (Sunny 16) |
| Heavy Overcast (`42°`) | `4,000` | `18,000` | `6,200` / `6,800` | `~13.2` |
| Golden Hour (`10°`) | `22,000` | `6,500` | `3,500` / `7,800` | `~12.9` |
| Civil Dawn (`4.5°`) | `2,500` | `1,800` | `2,800` / `8,000` | `~10.3` |
| Neutral 3-Point Studio | `~600` (area softboxes) | — | `5,600` | `~8.0` |
| Blue Hour Dusk (`-1.5°`) | `140` | `420` | `3,200` / `9,200` | `~7.7` |
| Clear Full Moon (`38°`) | `0.30` | `0.08` | `4,200` / `9,500` | `~-2.9` |

### Colour Temperature Chromaticity (`kelvin_to_linear_srgb`)

- **`1,667..=4,000 K`**: Kang et al. (2002) cubic spline fit to the Planckian blackbody locus (candles, tungsten, sunrise).
- **`4,500..=25,000 K`**: CIE 15:2004 D-series daylight illuminant locus (blended linearly across `4,000..=4,500 K`), ensuring `6,504 K` (CIE D65) resolves to neutral white `[1.0, 1.0, 1.0]` without the ~6% green drop of a raw blackbody curve.
- Normalized by maximum component so multiplying by a photometric intensity scalar preserves peak luminous energy.

**AAA practice adopted:** Sébastien Lagarde & Charles de Rousiers, *"Moving Frostbite to Physically Based Rendering 3.0"* (SIGGRAPH 2014); Unreal Engine Physical Lighting Units; Unity HDRP Physical Light Units; ISO 2720:1974.

---

## 2. Camera Exposure Model & Auto-Exposure Histogram

### Exposure Equations

- **Physical Camera (`ManualPhysicalCamera`)**:
  $$\mathrm{EV}_{100} = \log_2\!\left(\frac{N^2}{t} \cdot \frac{100}{S}\right)$$
  where $N$ is aperture f-stop, $t$ is shutter time in seconds, and $S$ is sensor ISO.
- **Reflected Light Meter Calibration (`K = 12.5`)**:
  $$\mathrm{EV}_{100} = \log_2\!\left(\frac{L \cdot 100}{K}\right), \qquad L = 2^{\mathrm{EV}_{100}} \cdot \frac{K}{100} = 2^{\mathrm{EV}_{100} - 3}$$
- **Incident Light Meter Calibration (`C = 250.0`)**:
  $$\mathrm{EV}_{100} = \log_2\!\left(\frac{E \cdot 100}{C}\right)$$
- **Frostbite Saturation-Based Exposure Scale**:
  $$L_{\max} = 1.2 \cdot 2^{\mathrm{EV}_{100}}, \qquad \text{exposure} = \frac{1}{L_{\max}}$$
  Applying `exposure` to scene luminance in nits maps a metered 18% middle-grey surface to `12.5 / (100 * 1.2) = 0.104167` linear regardless of scene brightness (exact scale invariance), leaving ~3.26 stops of highlight headroom below `1.0` before tone mapping.
- **Exposure Compensation (`compensation_ev`)**:
  Positive compensation brightens the image by *lowering* effective EV100 (`effective_ev100 = base_ev100 - compensation_ev`), matching physical camera EC dials, Frostbite, Unreal, and `crates/aether-render/src/cinema_post.rs`.

### 64-Bin Log-Luminance Histogram Auto-Exposure

`exposure::solve_histogram_ev100` mirrors the GPU compute pass in [`crates/aether-render/src/cinema_post.rs`](../../crates/aether-render/src/cinema_post.rs):

1. Bin `0` isolates near-black samples (`L < 1e-4 nits`) and is excluded from metering.
2. Bins `1..64` partition `[min_log2_luminance, max_log2_luminance]` (default `[-10.0, 18.0]`, 28 stops).
3. Lower tail (`low_percentile = 0.15`) and upper tail (`high_percentile = 0.90`) are trimmed to reject dark letterboxing and bright specular/solar fireflies.
4. The weighted mean log2 luminance converts to `raw_ev100`, clamps to `[min_ev100, max_ev100]`, and subtracts `compensation_ev`.
5. Temporal eye adaptation (`step_adaptation_ev100`) uses asymmetric exponential smoothing `1 - exp(-dt * speed)` with faster brightening (`adapt_speed_up = 3.0 stops/s`) than dark adaptation (`adapt_speed_down = 1.5 stops/s`).
6. **Pre-Exposure** (`pre_exposure_enabled: true`) is recommended whenever authoring outdoor `100,000+ lux` lighting so `RGBA16F` framebuffers (`f16::MAX = 65504`) never overflow.

---

## 3. Display Tone-Mapping Operators

`crates/aether-lookdev/src/tonemap.rs` defines five operators with deterministic `f64` (and `f32` parity) CPU reference implementations:

| Operator | Source / Engine Lineage | Recommended Role | `0.18` Linear -> Display sRGB | `1.00` Linear -> Display sRGB | `10.0` Linear -> Display sRGB |
| --- | --- | --- | ---: | ---: | ---: |
| `khronos_pbr_neutral` | Khronos Group glTF PBR Neutral | **Asset & Material Look-Dev** (zero hue shift below `0.76`) | `0.410` (`0.140` lin) | `0.939` (`0.869` lin) | `0.997` (`0.994` lin) |
| `agx` (`punch = 1.0` Base) | Troy Sobotka / Blender 4 / Godot 4.3+ / Aether `cinema_post.rs` | **General AAA / Stylized / Emissives** (graceful highlight desaturation) | `0.497` | `0.787` | `0.985` |
| `agx` (`punch = 1.12` Punchy) | Aether `CinemaPostConfig` default | **Cinematic Gameplay & Trailers** | `0.456` | `0.765` | `0.984` |
| `aces_fitted` | Stephen Hill ACES 1.x RRT+ODT fit / Unreal Engine | **HDR10 Mastering & Filmic Realism** | `0.359` (`0.106` lin) | `0.809` (`0.619` lin) | `0.988` (`0.974` lin) |
| `filmic_hable` | John Hable / Uncharted 2 (Naughty Dog) | **Stylized Filmic / Custom Shoulder-Toe Control** | `0.393` (`0.128` lin) | `0.733` (`0.493` lin) | `1.000` (`1.000` lin at `W/bias = 5.6`) |
| `aces_narkowicz` | Krzysztof Narkowicz / Aether `post.rs` sky pass | **Lightweight Fast Path / Mobile** | `0.553` (`0.267` lin) | `0.908` (`0.804` lin) | `0.996` (`0.991` lin) |

All operators are verified monotonic, bounded to `[0, 1]`, and safe on negative or extreme HDR inputs (`50,000+` linear).

---

## 4. Colour Management & HDR10 Standards

`crates/aether-lookdev/src/color.rs` derives exact CIE 1931 chromaticity conversion matrices directly from primary `(x, y)` coordinates and white points (D65 `[0.3127, 0.3290]`, ACES D60 `[0.32168, 0.33767]` with Bradford chromatic adaptation):

- **Working Spaces**: `linear_srgb` (Rec.709 primaries, D65 — current Aether renderer default) and `aces_cg` (AP1 primaries, D60).
- **Output Spaces & Transfer Functions**:
  - **SDR sRGB / Rec.709**: IEC 61966-2-1 piecewise transfer (`0.0031308` / `12.92` / `2.4`), `100 nits` reference white.
  - **Display P3 SDR**: DCI-P3 primaries (`R(0.68,0.32), G(0.265,0.69), B(0.15,0.06)`), D65 white, sRGB transfer.
  - **HDR10 (`rec2020_pq_hdr10`)**: ITU-R BT.2020 primaries (`R(0.708,0.292), G(0.170,0.797), B(0.131,0.046)`), D65 white, **SMPTE ST 2084 PQ** transfer (`m1 = 2610/16384`, `m2 = 2523/32`, `c1 = 3424/4096`, `c2 = 2413/128`, `c3 = 2392/128`, peak `10,000 nits`).
  - **HDR10 Paper White (ITU-R BT.2408)**: `203.0 nits` reference diffuse white (`58.07%` PQ signal), leaving `203..1000+ nits` headroom for specular highlights and emissives (adopted by Unreal Engine HDR output and Unity HDRP).
  - **HLG**: ITU-R BT.2100 Hybrid Log-Gamma OETF/inverse OETF also provided for broadcast reference.

---

## 5. Calibration References & Look-Dev Stage Scene

### Standard Look-Dev Targets

| Target | Linear Rec.709 Albedo | Metallic | Roughness | Purpose |
| --- | --- | ---: | ---: | --- |
| **Chrome Sphere** | `[0.97, 0.97, 0.97]` | `1.0` | `0.04` | 360° HDRI yaw/orientation, key/rim light vectors, reflection fidelity |
| **18% Middle Grey Sphere** | `[0.18, 0.18, 0.18]` | `0.0` | `0.92` | Exposure meter anchor (`0.461` sRGB un-tonemapped), shadow contrast ratio |
| **90% Diffuse White Sphere** | `[0.90, 0.90, 0.90]` | `0.0` | `0.95` | Highlight shoulder & diffuse white clipping detection |
| **3.1% Matte Black Sphere** | `[0.031, 0.031, 0.031]` | `0.0` | `0.95` | Shadow floor & crushed-black detection |
| **Macbeth ColorChecker Classic (24 patches)** | BabelColor / Pascale D65 sRGB -> linear | `0.0` | `0.92` | White balance, gamut transform, skin tone & hue-shift QA |

### Stage File (`scenes/lookdev_stage.aether`)

Generated deterministically by `aether_lookdev::generate_lookdev_stage_aether(&TurntableCameraSpec::default())` in the canonical `aether_scene v1` format loadable by `aether_core::world_doc::UnifiedScene::from_aether_text`:

- **44 materials**: 10 core calibration & shader-model materials + 10 roughness/metallic ramp materials (`0.1, 0.3, 0.5, 0.7, 0.9`) + all 24 Macbeth ColorChecker patches.
- **58 entities**:
  - `TurntableCamera` (entity 1, `active_camera=1`, `fov_deg = 40.0` matching `public/scenes/photoreal_studio.json`, bound to `script_id = "lookdev_turntable_orbit"` with radius `4.2 m`, height `1.55 m`, target `[0, 1.05, 0]`, `18 deg/s` orbit).
  - `KeyLight_5600K`, `FillLight_6500K`, `RimLight_6000K` (neutral 3-point rig aimed precisely at `[0, 1.0, 0]`).
  - `GroundCyclorama`, `StagePlinth`, 4 core spheres (`Sphere_Chrome`, `Sphere_Grey18`, `Sphere_DiffuseWhite`, `Sphere_MatteBlack`).
  - 10 PBR metallic/roughness ramp spheres (`Ramp_Dielectric_R10..90`, `Ramp_Metal_R10..90`).
  - 4 Shader-model test cards (`Card_DielectricNeutral`, `Card_ConductorGold`, `Card_SubsurfaceSkin`, `Card_ClearcoatPaint`).
  - `ColorChecker_Frame` + `ColorChecker_Patch_01..24` (4×6 grid).
  - `Mannequin_Root` + articulated `1.80 m` human-scale placeholder (Y-up, base-center pivot matching `docs/studio/budgets.json` character range `[1.0, 2.5] m`).

**AAA practice adopted:** VFX / Unreal / Decima / O3DE / Godot standard chrome-grey-ColorChecker look-dev turntable stage.

---

## 6. Versioned Preset Library (`presets/lookdev/*.lookdev.json`)

Schema: `aether.lookdev.preset.v1` (`version: 1`). **18 curated presets** ship under `presets/lookdev/` (and via `aether_lookdev::builtin_presets()`):

| Category | Preset ID | Lighting / Stack Summary | Exposure | Tonemap | Output |
| --- | --- | --- | --- | --- | --- |
| Time of Day | `tod_dawn` | 4.5° sun 2,500 lx (2800 K) + 1,800 lx sky + mist | Auto `[7, 13.5]` | AgX `1.08` | SDR sRGB |
| Time of Day | `tod_noon` | 68° sun 105,000 lx (5700 K) + 22,000 lx sky | Camera Sunny 16 | AgX `1.10` | SDR sRGB |
| Time of Day | `tod_golden_hour` | 10° sun 22,000 lx (3500 K) + froxel shafts | Auto `[9.5, 15.5]` | AgX `1.12` | SDR sRGB |
| Time of Day | `tod_overcast` | 42° diffused 4,000 lx + 18,000 lx cloud dome | Auto `[10, 15]` | Khronos PBR Neutral | SDR sRGB |
| Time of Day | `tod_dusk` | -1.5° twilight 140 lx + 420 lx ozone sky | Auto `[4, 10.5]` | AgX `1.10` | SDR sRGB |
| Time of Day | `tod_night` | 38° full moon 0.30 lx + 0.08 lx airglow | Auto `[-5, 1]` | AgX `1.05` | SDR sRGB |
| Studio Calibration | `studio_neutral_lookdev` | 5600 K 4:1 softbox 3-point rig, zero grading | Manual `EV 8.0` | Khronos PBR Neutral | SDR sRGB |
| Studio Rig | `studio_hero_character` | 5200 K key / 7000 K fill / 6000 K rim + 85 mm f/2.8 DoF | Camera `f/2.8 1/60` | AgX `1.12` | SDR sRGB |
| Studio Rig | `studio_product_highkey` | Overhead silk + twin side strips + cyclorama wash | Manual `EV 10.6 (+0.3)` | Khronos PBR Neutral | SDR sRGB |
| Studio Rig | `studio_noir_lowkey` | 8:1 hard 3200 K tungsten spot + rim + grain | Manual `EV 8.6 (-0.45)` | Hable Filmic | SDR sRGB |
| HDRI Descriptor | `hdri_studio_small_08` | Bundled `/scenes/photoreal-studio/studio_small_08_2k.hdr` (`+60°`) | Auto `[5, 12]` | AgX `1.06` | SDR sRGB |
| HDRI Descriptor | `hdri_clear_meadow_noon` | Unclipped 18-stop 4K meadow (68,000 lx, 1.45M nit peak) | Auto `[11, 17.5]` | ACES Fitted | SDR sRGB |
| HDRI Descriptor | `hdri_overcast_courtyard` | Neutral 6600 K 4K stone courtyard (10,500 lx) | Manual `EV 12.2` | Khronos PBR Neutral | SDR sRGB |
| HDRI Descriptor | `hdri_neon_alley_night` | Urban 4K night (18 lx, high-contrast emissive bloom) | Auto `[-1, 7]` | AgX `1.12` | SDR sRGB |
| Post Stack | `post_neutral_calibration` | Zero-bias identity stack (all effects off) | Manual `EV 9.0` | Khronos PBR Neutral | SDR sRGB |
| Post Stack | `post_cinematic_agx` | Full `cinema_post` stack: Karis bloom, DoF, MB, 33³ LUT, RTAO | Auto `[-4, 16]` | AgX `1.12` | SDR sRGB |
| Post Stack | `post_aces_hdr10` | Wide-gamut Rec.2020 PQ, 203 nits paper white, 1000 nits peak | Auto `[-4, 16]` | ACES Fitted | HDR10 PQ |
| Post Stack | `post_filmic_atmospheric` | Volumetric froxel fog + god-rays + warm/cool split grading | Auto `[-3, 16]` | Hable Filmic | Display P3 |

---

## 7. Validation & `AE-LKD-*` Diagnostic Codes

Registered in [`crates/aether-diag/src/codes.rs`](../../crates/aether-diag/src/codes.rs) and mirrored in [`docs/diag/codes.json`](../diag/codes.json):

| Code | Severity | Auto Fix | Meaning |
| --- | --- | :---: | --- |
| `AE-LKD-0001` | `error` | no | Look-dev preset JSON parse failure |
| `AE-LKD-0002` | `error` | no | Unsupported look-dev schema identifier or version |
| `AE-LKD-0101` | `error` | no | Non-finite (`NaN` / `inf`) lighting, exposure, or post parameter |
| `AE-LKD-0102` | `error` | yes | Photometric unit (lux, nits, lumens, candelas, Kelvin, EV100, f-stop, shutter, ISO, cones) out of physical bounds |
| `AE-LKD-0103` | `error` | yes | Post-process parameter (bloom, vignette, grain, grading, LUT size, DoF, motion blur, AO, fog) out of bounds |
| `AE-LKD-0104` | `error` | no | Colour management mismatch (non-linear working space, SDR with PQ/HLG, peak < paper white, HDR10 < 400 nits) |
| `AE-LKD-0201` | `error` | yes | Camera exposure (`manual` or `auto_histogram` clamp range) diverges from scene lighting by `> 3.0` stops |
| `AE-LKD-0202` | `warning` | no | CPU look-dev probe estimates clipped whites (`90%` diffuse white `>= 0.992` sRGB or `> 4.0` exposed linear) |
| `AE-LKD-0203` | `warning` | no | CPU look-dev probe estimates crushed shadows (`18%` grey `< 0.22` sRGB or `3.1%` black `< 0.018` sRGB; relaxed to `0.14` / `0.008` for `low_key`/`night`) |
| `AE-LKD-0204` | `error` | yes | Auto-exposure `min_ev100 >= max_ev100`, inverted percentiles, invalid bin count, or non-positive adaptation speed |
| `AE-LKD-0301` | `warning` | no | Light count exceeds platform tier `max_dynamic_lights` (`docs/studio/budgets.json`) or renderer `MAX_POINT_LIGHTS` (`128`) |
| `AE-LKD-0302` | `error` | no | HDRI descriptor invalid path, non-2:1 equirectangular resolution, or `peak < mean` luminance |
| `AE-LKD-0401` | `error` | no | Look-dev calibration stage missing required reference geometry, Macbeth patches, mannequin, or turntable camera |

---

## 8. Honest Limits & Follow-Up Integration

- **Pure CPU Data & Validation Crate**: `aether-lookdev` deliberately has zero GPU dependencies (`wgpu` is not linked). Applying a `LookDevPreset` to live `AtmosphereConfig`, `CinemaPostConfig`, `RtaoConfig`, `WeatherRenderState`, and swapchain HDR10 output requires a thin adapter in `aether-render` / `aether-host`.
- **Single-Point CPU Exposure Estimator**: `estimate_scene_exposure` probes Lambertian targets at the canonical look-dev stage origin `[0, 1, 0]` without occlusion, GI bounce, or image-space specular integration. It reliably catches multi-stop miscalibrations, white clipping, and black crushing at authoring/CI time, but does not replace GPU visual-gate captures (`native_capture_png`).
- **HDRI & LUT Asset Paths**: `hdri_studio_small_08` points at the bundled `/scenes/photoreal-studio/studio_small_08_2k.hdr`. Other HDRI (`assets/hdri/*.exr`) and LUT (`assets/luts/*.cube`) paths are descriptor placeholders until binary asset packs are checked in or fetched.
- **Turntable Runtime Script**: `scenes/lookdev_stage.aether` attaches `script_id = "lookdev_turntable_orbit"` with orbit variables; runtime execution of that script ID inside `aether-host` / Luau is a follow-up wiring task (pure CPU pose evaluation is available today via `TurntableCameraSpec::evaluate_pose`).
