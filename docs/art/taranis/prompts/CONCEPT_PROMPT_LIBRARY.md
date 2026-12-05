# TARANIS Concept & Material Prompt Library

Production-ready image-generation prompts aligned with [ART_BIBLE.md](../ART_BIBLE.md), [data/color-profiles.json](../data/color-profiles.json), [data/material-library.json](../data/material-library.json), [data/lighting-presets.json](../data/lighting-presets.json), and Aether's `aether.artbible.v1` style profiles (`data/style-profile.json` & `data/style-profiles/*.json`).

Machine-readable source of truth: **[concept-prompts.json](concept-prompts.json)** (`taranis.concept_prompts.v1`, 33 cross-validated prompts spanning every TARANIS asset class). No binary images are committed in this docs/data scope.

---

## 1. Prompt Anatomy Formula

Every new TARANIS prompt MUST follow this 6-part structure so Grok, Gemini, and `aether-artgen` output stays consistent across all 5 acts:

1. **Framing & Deliverable Type:** Specify exact view and camera (`"Wide cinematic keyframe, 35mm"`, `"Orthographic front/side turnaround on neutral mid-grey backdrop with 1.78 m scale bar"`, or `"Seamless tileable orthographic top-down PBR albedo, 4.0 m × 4.0 m, flat shadowless diffuse"`).
2. **Canonical Subject & Exact Proportions:** Pull dimensions and parts directly from `ART_BIBLE.md` Section 10 (e.g., VX-4 11.5" barrel + 6-pos stock + ribbed polymer mag + 3-o'clock light + 12-o'clock laser; Rover enclosed 4-door station wagon with no rear-door spare).
3. **Calibrated Swatch Anchors:** Cite hex codes from `data/color-profiles.json` (`#232528` Wraith matte black, `#3B3F43` Vanguard charcoal, `#4A5D3F` Cat-4 Acid sky, `#D6DEE6` Caldera snow, `#1F3A2E` vitrified glass, `#3CE6F2` lattice cyan, `#E89B3C` human amber).
4. **Physical Wear & Material Response:** State wetness, mud, frost, pitting, chamfer wear, rust bloom, or fabric weave explicitly — never "clean" or "sleek".
5. **Lighting & Tone Contract:** Name the exact lighting mood (`lighting-presets.json`) and AgX filmic roll-off; for tileable PBR materials, explicitly demand **flat, shadowless, delighted diffuse** so `aether-validate` (`AE-VAL-0305` / `AE-GEN-0501`) passes cleanly.
6. **Negative Guardrail Block:** Append the universal TARANIS negative list plus any asset-specific canon flaw bans (e.g., no glowing NVG lenses, no stockless VX-4, no yellow-tan parkas, no readable gibberish text, no boats in Sunken Basin).

---

## 2. Provider Calibration Guide

| Provider | Model / Tool | Best For | Operational Notes |
| --- | --- | --- | --- |
| **Grok** | `grok-2-image` (`XAI_API_KEY` / `GROK_API_KEY`) | Moody biome keyframes, weather look-dev stills, lighting/VFX mood frames. | Concatenate `positive_prompt` + `" Avoid: "` + `negative_prompt`. Grok responds well to concrete optical lens specs (`35mm`, `50mm telephoto`) and physical lighting temperatures. |
| **Gemini** | `gemini-2.5-flash-image` (`GEMINI_API_KEY` / `GOOGLE_API_KEY`) | Multi-view character/weapon/vehicle orthographic turnaround sheets (`16:9`, `2752×1536`), diegetic UI plates, base-building tier grids. | Explicitly ban text/lettering on patches, shields, and watches (`"zero readable words"`) and specify left/right anatomy explicitly (e.g., Rook's burn scar on his **left**). |
| **`aether-artgen`** | `crates/aether-artgen` (PR #814, `--provider procedural\|grok\|gemini`) | Seamless tileable PBR material sets (`T_<Stem>`, `_N`, `_ORM`, `_H`, `M_<Stem>.mtl` + `.aether.meta`). | Pass `--style docs/art/taranis/data/style-profiles/<biome>.json --convention opengl`. Automatically delights albedos into `60..=200`, derives OpenGL normals & horizon AO, packs glTF ORM, and validates with `aether-validate`. |

> **Remember (`docs/pipeline/ARTGEN.md`):** `aether-artgen` remote HTTP providers (`grok`, `gemini`) require building `aether-artgen` with `--features http` (and a TLS backend in `Cargo.lock`). Use `--provider procedural` for offline deterministic look-dev smoke tests.

---

## 3. Universal TARANIS Negative-Prompt Block

Include in every prompt unless a specific exception applies:

```text
clean sci-fi chrome, neon cyberpunk strips, glowing night-vision goggles, bright blue or green NVG lenses, weapon camouflage skins, glossy factory-new plastic, Saturn-like giant planetary rings, readable gibberish text, stockless AR buffer tube, wooden AK furniture on VX-4, anime cel shading, oversaturated HDR orange-and-teal, fantasy magic sparkles
```

---

## 4. Prompt Catalogue Index

All 33 entries in [concept-prompts.json](concept-prompts.json) are cross-validated against `color-profiles.json`, `material-library.json`, `lighting-presets.json`, `style-profiles/*.json`, and Aether's `^(SM|SK|T|M|A|VO)_[A-Za-z0-9_]+$` asset naming gate:

| Prompt ID | Category | Asset Stem | Act / Biome | Style Profile | Lighting Preset |
| --- | --- | --- | --- | --- | --- |
| `env_timberline_crash_site_alpha` | Environment | `SM_TIMB_CrashSiteAlpha` | Act I / Timberline | `timberline.json` | `timberline_dusk_crash_opening` |
| `env_timberline_acid_squall_base` | Environment | `SM_TIMB_AcidSquallClearing` | Act I / Timberline | `timberline.json` | `timberline_acid_squall_cat4` |
| `env_basin_hydro_dam_spore_night` | Environment | `SM_BASN_HydroDamNight` | Act II / Basin | `sunken-basin.json` | `basin_spore_night` |
| `env_haven_tunnel_hub` | Landmark | `SM_HAVN_MainHallInterior` | Act II / Haven | `sunken-basin.json` | `haven_bunker_interior` |
| `env_caldera_blizzard_borealis` | Environment | `SM_CALD_GeothermalRelay` | Act III / Caldera | `whiteout-caldera.json` | `caldera_whiteout_blizzard` |
| `env_wastes_glass_highway_fob` | Environment | `SM_WST_VitrifiedHighway` | Act IV / Glass Wastes | `glass-wastes.json` | `glass_wastes_harsh_day` |
| `env_spire_core_perimeter_and_hanging_forest` | Landmark | `SM_SPIR_AnchorSpireBase` | Act V / Spire Core | `spire-core.json` | `spire_core_gravity_storm` |
| `env_architect_chamber_shaft` | Landmark | `SM_SPIR_ArchitectChamber` | Act V / Spire Core | `spire-core.json` | `architect_chamber_interior` |
| `char_player_squad_loadout_tiers` | Character | `SK_CHAR_SquadTiers123` | Global | `style-profile.json` | `timberline_overcast_day` |
| `char_npc_rook_kaelen_mercer` | Named NPC | `SK_CHAR_Rook` | Act II / Haven | `sunken-basin.json` | `haven_bunker_interior` |
| `char_npc_elena_and_maya` | Named NPC | `SK_CHAR_ElenaAndMaya` | Act II / Haven | `sunken-basin.json` | `haven_bunker_interior` |
| `char_faction_vanguard_vs_wraith_iff` | Faction IFF | `SK_CHAR_VanguardVsWraith` | Act IV / Glass Wastes | `glass-wastes.json` | `timberline_overcast_day` |
| `char_faction_glass_scavengers_vex` | Faction | `SK_CHAR_GlassScavengers` | Act IV / Glass Wastes | `glass-wastes.json` | `glass_wastes_harsh_day` |
| `crtr_timber_stalker_and_alphas` | Wildlife | `SK_CRTR_ValleyWildlifeSet` | Act I–II / Timberline | `timberline.json` | `timberline_overcast_day` |
| `crtr_loom_weaver_construct` | Anomaly | `SK_CRTR_LoomWeaver` | Act V / Spire Core | `spire-core.json` | `architect_chamber_interior` |
| `boss_ravager04_logging_mech` | Boss | `SK_BOSS_Ravager04` | Act I / Timberline | `timberline.json` | `timberline_dusk_crash_opening` |
| `boss_mire_siren_amphibian` | Boss | `SK_BOSS_MireSiren` | Act II / Basin | `sunken-basin.json` | `basin_spore_night` |
| `boss_cryo_goliath_drilling_mech` | Boss | `SK_BOSS_CryoGoliath` | Act III / Caldera | `whiteout-caldera.json` | `caldera_whiteout_blizzard` |
| `wpn_vx4_tactical_carbine_master` | Hero Weapon | `SK_WPN_VX4Carbine` | Global | `style-profile.json` | `timberline_overcast_day` |
| `wpn_aegis01_and_lattice_carbine` | Hero Weapon | `SK_WPN_EndgameRifles` | Act IV–V / Spire Core | `spire-core.json` | `timberline_overcast_day` |
| `veh_armored_4x4_rover_master` | Hero Vehicle | `SK_VEH_ArmoredRover` | Act II–IV / Global | `style-profile.json` | `timberline_overcast_day` |
| `veh_vanguard_convoy_charcoal` | Enemy Vehicle | `SK_VEH_VanguardConvoy` | Act IV / Glass Wastes | `glass-wastes.json` | `glass_wastes_harsh_day` |
| `bldg_four_tier_modular_walls` | Base Building | `SM_BLDG_WallTiers1to4` | Global | `style-profile.json` | `timberline_overcast_day` |
| `prop_echo7_and_base_repair_core` | Hero Prop | `SM_PROP_Echo7AndCore` | Global | `style-profile.json` | `haven_bunker_interior` |
| `prop_crafting_stations_workshop` | Base Station | `SM_PROP_BaseWorkshopKit` | Act I–III / Timberline | `timberline.json` | `haven_bunker_interior` |
| `mat_tile_pnw_wet_basalt` | PBR Tile (`artgen`) | `M_TIMB_WetBasalt` | Act I / Timberline | `timberline.json` | `timberline_overcast_day` |
| `mat_tile_wastes_trinitite_glass` | PBR Tile (`artgen`) | `M_WST_TrinititeGlass` | Act IV / Glass Wastes | `glass-wastes.json` | `glass_wastes_harsh_day` |
| `mat_tile_caldera_wind_snow` | PBR Tile (`artgen`) | `M_CALD_WindPackedSnow` | Act III / Caldera | `whiteout-caldera.json` | `caldera_clear_cold_day` |
| `mat_tile_t3_brutalist_concrete` | PBR Tile (`artgen`) | `M_BLDG_ConcreteTier3` | Act II–V / Basin | `sunken-basin.json` | `basin_haze_day` |
| `mat_tile_lattice_carbon_weave` | PBR Tile (`artgen`) | `M_SPIR_LatticeWeave` | Act V / Spire Core | `spire-core.json` | `architect_chamber_interior` |
| `vfx_wraith_perimeter_lasers_rain` | VFX Look-Dev | `SM_VFX_WraithRainLasers` | Act IV / Spire Core | `spire-core.json` | `spire_core_gravity_storm` |
| `ui_visor_hud_blizzard_lookdev` | UI / Visor | `T_UI_VisorHudBlizzard` | Act III / Caldera | `whiteout-caldera.json` | `caldera_whiteout_blizzard` |
| `ui_diegetic_tablet_and_watch` | Diegetic UI | `T_UI_TabletAndWatch` | Act I / Timberline | `timberline.json` | `timberline_ring_night` |
