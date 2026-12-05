# TARANIS Art Bible & Look-Dev Kit

Shippable art direction, physically calibrated look-dev profiles, asset production specs, concept prompt library, and deterministic validation tooling for **TARANIS** on **Aether Runtime** (`Schill-Labs/aether-runtime`).

This package translates the TARANIS game design (`Schill-Labs/taranis`: `STORY_CANON.md`, `bible/05`–`18`) into an enforceable AAA art contract aligned directly with Aether's live rendering, validation, import, cook, and art-generation systems.

---

## Directory Layout

| Path | Schema / Kind | Purpose |
| --- | --- | --- |
| [ART_BIBLE.md](ART_BIBLE.md) | Markdown | Master AAA art bible: pillars, fantasy/tone, references & mood boards, shape/silhouette, PBR material language, act/biome colour script, lighting, VFX, UI/typography, character/creature/env/prop rules, camera, accessibility, do/don't lists. |
| [ASSET_PRODUCTION_SPECS.md](ASSET_PRODUCTION_SPECS.md) | Markdown | Production contract tied directly to `aether-validate`, `aether-asset gameready`, `presets/import/*.json`, `aether-cook`, `aether-fbx`, and `aether-artgen`. |
| [data/color-profiles.json](data/color-profiles.json) | `taranis.color_profiles.v1` | 11 palettes (128 swatches with hex, 8-bit sRGB, exact IEC 61966-2-1 linear RGB, WCAG luminance, usage roles), 30 verified contrast pairs, 4 colour-blind/high-contrast remaps, and 8 AgX/`CinemaPostConfig` + ASC-CDL colour-grade LUT presets. |
| [data/material-library.json](data/material-library.json) | `taranis.material_library.v1` | 25 PBR material classes with sRGB/linear albedo bounds, binary metalness, non-flat roughness ranges, IOR/F0, dynamic weathering response, Aether `SubstrateBxdfModel` + `MaterialExtras` parameters, penetration resistance, and acoustic absorption. |
| [data/lighting-presets.json](data/lighting-presets.json) | `taranis.lighting_presets.v1` | 15 act/biome/weather lighting look presets with EV100/Lux/Kelvin calibration mapped directly to `AtmosphereConfig`, `WeatherRenderState`, `VolumetricCloudsConfig`, and `CinemaPostConfig`. |
| [data/style-profile.json](data/style-profile.json) | `aether.artbible.v1` | Master TARANIS style profile conforming verbatim to `crates/aether-artgen/src/style.rs` (PR #814). |
| `data/style-profiles/*.json` | `aether.artbible.v1` | 5 per-biome style profiles (`timberline.json`, `sunken-basin.json`, `whiteout-caldera.json`, `glass-wastes.json`, `spire-core.json`) ready for `aether-artgen material --style`. |
| [prompts/concept-prompts.json](prompts/concept-prompts.json) | `taranis.concept_prompts.v1` | Machine-readable prompt library per asset class for Grok (`grok-2-image`), Gemini (`gemini-2.5-flash-image`), and `aether-artgen`, cross-linked to swatches, materials, lighting presets, and canonical flaw blacklists. |
| [prompts/CONCEPT_PROMPT_LIBRARY.md](prompts/CONCEPT_PROMPT_LIBRARY.md) | Markdown | Art-director prompt anatomy, provider guide, negative-prompt guardrails, and quick-copy catalogue. |
| [tools/validate_art_bible.py](tools/validate_art_bible.py) | Python 3 (stdlib) | Deterministic validator checking JSON schemas, hex-to-linear math, `[30, 240]` world albedo compliance, WCAG 2.1 contrast pairs, Machado (2009) CVD simulation, PBR rules, lighting bounds, `aether.artbible.v1` conformance, and cross-references. |
| [tools/test_validate_art_bible.py](tools/test_validate_art_bible.py) | Python `unittest` | Deterministic test suite covering happy paths, edge cases, and negative/failure cases. |

---

## Coordination with In-Flight Engine Systems

### 1. `aether-artgen` (`aether.artbible.v1`, PR #814 `cursor/artgen-pbr-pipeline-09d6`)

`crates/aether-artgen/src/style.rs` defines `STYLE_SCHEMA = "aether.artbible.v1"` parsed via `RawStyle`:

```json
{
  "schema": "aether.artbible.v1",
  "name": "taranis-timberline",
  "palette": [[59, 62, 66], [46, 61, 49]],
  "roughness": [0.35, 0.94],
  "metallic": null,
  "normal_strength": 4.2,
  "max_deviation": 0.20,
  "tile": "offset",
  "normal_convention": "opengl"
}
```

- `data/style-profile.json` and all five `data/style-profiles/*.json` files conform **verbatim** to `RawStyle`'s types, bounds, and enums (`tile` in `{"offset", "hist"}`, `normal_convention` in `{"opengl", "directx"}`, `palette` as `Vec<[u8; 3]>`).
- Because `RawStyle` does not set `deny_unknown_fields`, the optional `taranis_meta` object links each style profile back to `color-profiles.json` swatch IDs without breaking `StyleProfile::parse`.
- Every `palette` triple in every TARANIS style profile is a calibrated `world_albedo` swatch sitting inside Aether's legal `[30, 240]` sRGB mean window so `aether-artgen`'s post-write `aether-validate` pass never fires `AE-VAL-0301` or `AE-VAL-0302`.
- `normal_convention` defaults to `"opengl"` to match Aether's visbuffer and glTF `+Y` green convention (`docs/pipeline/ARTGEN.md`). Use `--convention directx` only when sourcing Unreal/DirectX-encoded maps (which sets `flip_green: true`).
- `aether-artgen` owns diagnostic codes `AE-ART-0001` through `AE-ART-0201` in `crates/aether-diag/src/codes.rs`. This scope adds no `AE-ART` codes and does not touch `crates/aether-diag`.

### 2. Studio Knowledge Base (PR #813 `cursor/studio-kb-c033`)

- All hard asset gates in [ASSET_PRODUCTION_SPECS.md](ASSET_PRODUCTION_SPECS.md) match `Rules::standard()` (`crates/aether-validate/src/rules.rs`), `gameready` (`crates/aether-assetkit`), `presets/import/*.json`, `PlatformProfile` (`crates/aether-render/src/platform.rs`), and `docs/studio/budgets.json`.
- TARANIS's leaner per-asset production targets (30k hero weapon/vehicle, 25k character/enemy, 8k prop from `Schill-Labs/taranis/bible/06`) are documented alongside Aether's hard validator ceilings (120k hero, 80k character, 20k prop, 8k foliage, 2k UI) so teams stay well under budget while never violating engine gates.

### 3. Live `aether-render` & `aether-core` Struct Mappings

Every numerical field in `data/lighting-presets.json`, `data/color-profiles.json`, and `data/material-library.json` maps to real structs already shipped in this repository:

| Data File Block | Engine Struct | Source File |
| --- | --- | --- |
| `color_grade_luts[].aether_cinema_post` | `CinemaPostConfig` | `crates/aether-render/src/cinema_post.rs` |
| `presets[].aether_atmosphere` | `AtmosphereConfig` | `crates/aether-render/src/atmosphere.rs` |
| `presets[].aether_weather_render` | `WeatherRenderState` | `crates/aether-render/src/weather_render.rs` |
| `presets[].aether_clouds` | `VolumetricCloudsConfig` | `crates/aether-render/src/post.rs` |
| `materials[].aether_substrate_model` | `SubstrateBxdfModel` | `crates/aether-render/src/substrate.rs` |
| `materials[].aether_material_extras` | `MaterialExtras` | `crates/aether-render/src/texture.rs` |
| `materials[].aether_procedural_kind` | `PhotorealMaterialKind` | `crates/aether-render/src/pbr_materials.rs` |
| Weather visibility (`sigma_t = ln(10)/V`) | `FrontDefinition`, `FroxelUniformsGpu` | `crates/aether-core/src/weather_fronts.rs`, `crates/aether-render/src/froxel_fog.rs` |

---

## AAA Practices Adopted & Citations

1. **Frostbite Physically Based Shading & Light Calibration (Sébastien Lagarde & Charles de Rousiers, SIGGRAPH 2014 — *Moving Frostbite to Physically Based Rendering*)**:
   - Exact IEC 61966-2-1 piecewise sRGB-to-linear transfer function rather than a flat `pow(2.2)` shortcut (which introduces significant dark-end error on charcoal/basalt/gunmetal albedos).
   - Calibrated dielectric reflectance bounds (`[30, 240]` sRGB, matching Aether's `AE-VAL-0301`/`0302`), binary metalness discipline (`AE-VAL-0303`), and photometric light calibration in Lux, Lumens, Kelvin, and EV100 (Sunny 16 baseline `~100,000 lux` / `EV100 14.8–15.4` for Glass Wastes Heat Dome vs. `18,000 lux` / `EV100 11.8` for PNW overcast Timberline).
2. **Troy Sobotka AgX Filmic Display Rendering Transform (implemented natively in `crates/aether-render/src/cinema_post.rs`)**:
   - Replaces legacy ACES hue-skew/highlight burnout with AgX inset-matrix + Log2 + sigmoid highlight roll-off, preserving cyan lattice cores (`#3CE6F2`), purple Spire lightning (`#8A5CFF`), molten Caldera cracks (`#F06424`), and snowfield highlights (`#D6DEE6`) cleanly without channel clipping.
   - All biome colour grades operate upstream in scene-linear space via `CinemaPostConfig` (and optional 33³ tetrahedral `.cube` LUTs), never baked into diffuse albedo textures.
3. **Naughty Dog & Guerrilla Games (Decima) Pipeline-Contract Art Bibles (Naughty Dog GDC 2012 & SIGGRAPH 2016 Tech Art; Guerrilla GDC *Art Process* & *Asset Production*)**:
   - The art bible is an enforceable production contract, not an inspirational mood board: every style pillar defines explicit refusals, every material maps to an automated gate, and texel density (`256 / 512 / 1024 / 2048 px/m` by camera proximity) enforces uniform crispness across modular kits and external outsourcing.
4. **Bruneton & Hillaire Physical Sky & Froxel Volumetric Scattering (implemented natively in `atmosphere.rs` and `froxel_fog.rs`)**:
   - Unified `sigma_t = ln(10) / visibility_m` extinction ties gameplay/AI sight caps (`80 m` Downpour, `35 m` Acid Squall, `15 m` Whiteout Blizzard, `20 m` Sandstorm, `40 m` Spore Cloud) directly to the GPU froxel volume.
5. **WCAG 2.1 Contrast & Machado (2009) Dichromacy Accessibility**:
   - HUD/menu pairs validated mathematically against WCAG 2.1 (`4.5:1` AA normal text, `7.0:1` AAA target, `3.0:1` large text / UI components), including worst-case alpha compositing of subtitles over Caldera snow (`#D6DEE6`) and Heat Dome sky (`#EDE4CC`).
   - Dedicated Protanopia, Deuteranopia, and Tritanopia remaps validated under full Machado (2009) dichromacy matrices to guarantee both simulated contrast `>= 4.5:1` and pairwise perceptual CIE76 ΔE `>= 16.0`, paired with mandatory non-colour shape redundancy (WCAG 1.4.1).

---

## Limits & Explicit Non-Claims

- **No Lumen / Nanite / Hardware RT claims:** Aether's native PBR path (`docs/pbr.md`) uses GGX metallic-roughness, EnvRadiance IBL, MirrorDepth SSR, BounceField 8-tap GI, ContactShade crevice darkening, TraceSeal ray shadows/reflections, and Intent Weave frame presentation. Do not refer to these as Lumen or Nanite.
- **No runtime 3D `.cube` LUT loader claimed yet:** `CinemaPostConfig` ships analytic filmic grading (`color_temperature`, `color_tint`, `saturation`, `contrast`, `shadows_tint`, `highlights_tint`, `agx_punch`) upstream of AgX. The `asc_cdl` and `33x33x33 .cube` fields in `color-profiles.json` are DCC/grading-suite reference specifications until a 3D LUT texture binding is added to `cinema_post.rs`.
- **Single-file image import limit:** Per `docs/pipeline/CLI.md`, `aether-asset import` returns `AE-IMP-0003` on bare `.png`/`.jpg` files; textures enter via mesh/material sidecars or `aether-artgen`.
- **Platform cook limits:** `aether-cook` caps texture edges by tier (`4096` PC Ultra/PS5/XSX, `2048` min-spec/Series S/Switch 2, `1024` Switch) and currently refuses `meta_quest_3` and `apple_vision_pro` (no ASTC encoder).
- **No binary images generated:** All concept prompts in `prompts/` are text/JSON specifications ready for Grok/Gemini image generation or `aether-artgen`; no `.png`/`.jpg` renders are committed in this docs/data scope.
- **TARANIS design tags preserved:** Where a design figure in `Schill-Labs/taranis` is unconfirmed (`N`) vs. Gemini canon (`G`) vs. concept art (`A`) vs. PBR-calibrated for Aether's `[30, 240]` or WCAG `4.5:1` gate (`Calibrated`), `source_tag` preserves full provenance.

---

## Validation Command

Run the standalone deterministic validator and its unit tests from the repository root:

```powershell
python docs/art/taranis/tools/validate_art_bible.py
python -m unittest discover -s docs/art/taranis/tools -p "test_*.py" -v
```
