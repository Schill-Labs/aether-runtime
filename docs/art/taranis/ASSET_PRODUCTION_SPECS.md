# TARANIS Asset Production Specifications

**Contract scope:** Every 3D mesh, texture set, material, skeletal rig, LOD chain, collision hull, and UI atlas produced for **TARANIS** on **Aether Runtime**.

**Authority & alignment:** Every hard gate below is copied directly from Aether's live crates (`crates/aether-validate/src/rules.rs`, `crates/aether-assetkit/src/gameready/`, `presets/import/*.json`, `crates/aether-render/src/platform.rs`, `crates/aether-fbx`, `docs/pipeline/*`, and PR #813 `docs/studio/budgets.json` / PR #814 `docs/pipeline/ARTGEN.md`). Where TARANIS's game design (`Schill-Labs/taranis/bible/06` & `bible/17`) specifies leaner **production targets** than Aether's hard validator ceiling, **both** numbers are listed: aim for the TARANIS target, never exceed the Aether hard gate.

---

## 1. Coordinate System, Units & Pivots

| Property | Standard | Enforced By | Code on Miss |
| --- | --- | --- | --- |
| Up axis | **+Y up**, right-handed | `aether-validate`, `gameready`, `aether-fbx` | `AE-VAL-0404`, `AE-GEN-0102` |
| Forward axis | **-Z forward** (characters & weapons face -Z in bind pose; vehicles drive -Z) | Rig/asset review | — |
| Linear unit | **1.0 unit = 1.0 metre** | `aether-validate` (`[0.01, 500.0] m`), `gameready` | `AE-VAL-0403`, `AE-GEN-0101` |
| Pivot origin | **Base center** (XZ centered on bounds, Y at bottom `y = 0.0`) | `gameready` | `AE-GEN-0103` |
| Modular building grid | **3.0 m × 3.0 m** footprint cell, **2.4 m** storey height, **1.0 m × 2.1 m** doorway | TARANIS `bible/09` s4 | — |
| Legal source containers | **glTF 2.0 / GLB** (preferred), **Binary FBX 7.1–7.7** (`aether-fbx` native), **OBJ/MTL**, **PNG/PPM** (textures via material/`artgen`), **WAV/FLAC/OGG/OPUS** | `aether-asset import` | `AE-IMP-0001` (DRM), `AE-IMP-0003` |
| Forbidden source formats | **`.uasset`, `.unitypackage`, `.umap`** — hard refused | `aether-asset import` | `AE-IMP-0001` |

> **FBX Binary unit rule (`docs/pipeline/FBX.md`):** `aether-fbx` parses Kaydara Binary FBX 7.1–7.7 natively, automatically multiplies positions by `UnitScaleFactor / 100` (converting Mixamo cm → metres), and rotates Z-up/X-up into right-handed Y-up without flipping winding. Do not double-rotate via sidecar presets. Note that `aether-fbx` skips NURBS, lines, embedded media, and blend shapes; export glTF/GLB whenever blend shapes or custom tangents are required.

---

## 2. Asset Naming Conventions

`aether-validate` enforces the regex:

```regex
^(SM|SK|T|M|A|VO)_[A-Za-z0-9_]+$
```

Violations emit **`AE-VAL-0101`** (Error). No spaces, hyphens, or Epic-only prefixes (`WBP_`, `BP_`, `MI_`, `NS_`) unless a project `aether.rules.json` explicitly extends the regex.

### Prefix & Taxonomy Pattern

```text
<Prefix>_<DomainOrBiome>_<AssetName>[_<Variant>][_<MapOrLODSuffix>].<ext>
```

| Prefix | Asset Type | Examples |
| --- | --- | --- |
| `SM_` | Static Mesh (props, architecture, terrain rocks, modular building pieces, non-deforming attachments) | `SM_TIMB_CabinWallT1_300x240`, `SM_WST_TankWreck_01`, `SM_PROP_BaseRepairCore` |
| `SK_` | Skeletal Mesh (characters, creatures, mechs, firearms with moving bolts/slides, vehicles with suspension/turrets) | `SK_CHAR_Rook`, `SK_CRTR_TimberStalker`, `SK_BOSS_CryoGoliath`, `SK_WPN_VX4Carbine`, `SK_VEH_ArmoredRover` |
| `T_` | Texture Map (albedo, normal, ORM, height, emissive, UI atlas) | `T_WPN_VX4Carbine`, `T_WPN_VX4Carbine_N`, `T_WPN_VX4Carbine_ORM`, `T_UI_HudAtlas` |
| `M_` | Material (`M_<stem>.mtl` / `M_<stem>.artgen.json`) | `M_TIMB_WetBasalt`, `M_WST_VitrifiedGlass`, `M_CHAR_WraithArmour` |
| `A_` | Animation Clip | `A_CHAR_VX4_ReloadEmpty`, `A_CRTR_Boar_ScrapeWarn` |
| `VO_` | Voice-Over Audio (48 kHz) | `VO_ECHO7_Act1_AcidSquallOnset`, `VO_Rook_HavenArrival_01` |

### Biome / Domain Codes (Recommended Sub-Prefix)

`TIMB` (Fractured Timberline), `BASN` (Sunken Basin), `HAVN` (Haven Hub), `CALD` (Whiteout Caldera), `WST` (Glass Wastes), `SPIR` (Spire Core), `CHAR` (Human characters/factions), `CRTR` (Wildlife/creatures), `BOSS` (Bosses), `WPN` (Weapons & attachments), `VEH` (Vehicles & wrecks), `BLDG` (4-tier modular base building), `PROP` (Stations, loot, tools), `VFX` (Particles/decals), `UI` (HUD/tablet/menus).

### Mandatory Texture & LOD Stem Suffixes

`aether-validate` and `aether-asset` recognize these exact suffixes:

| Suffix | Meaning | Color Space | Validation Rule |
| --- | --- | --- | --- |
| *(none)* | Base Color / Albedo | sRGB | Mean sRGB byte in `[30, 240]` (`AE-VAL-0301`/`0302`); delight `\|r\| < 0.85` (`AE-VAL-0305`) |
| `_ORM` | Packed Occlusion (R), Roughness (G), Metallic (B) | Linear | Roughness variance > `1e-6` (`AE-VAL-0304`); Metallic within `0.1` of `0` or `1` (`AE-VAL-0303`) |
| `_N` or `_Normal` | Tangent-Space Normal Map | Linear | Preset `normal_map` (`bc5`, `srgb: false`; `flip_green: false` for OpenGL, `true` for DirectX/Unreal) |
| `_H` | Linear Height / Displacement | Linear | `aether-artgen` height map |
| `_E` | Linear Emissive Mask | Linear HDR | Shares one of the `<= 4` material slots |
| `_R` / `_M` | Unpacked Roughness / Metallic (discouraged; prefer `_ORM`) | Linear | Checked by `aether-validate` when present |
| `_LOD1`, `_LOD2`, `_LOD3` | Consecutive LOD sibling meshes | — | Same extension as source; min 3 total levels (`LOD0` + `_LOD1` + `_LOD2`, `AE-VAL-0405`) |

---

## 3. Polygon, Class Size, Material & Collision Budgets

Every asset brief MUST declare one of Aether's 6 budget classes (`prop`, `hero`, `character`, `foliage`, `ui`, `default`) and one import preset from `presets/import/*.json`.

| TARANIS Asset Category | Aether Class | Import Preset | TARANIS LOD0 Target (Tris) | Aether Hard Gate (`AE-VAL-0201` / `AE-GEN-0204`) | Longest-Axis Size Band (`AE-GEN-0101`) | Materials Max (`AE-VAL-0203`) | Collision Fit (`<= 16` Hulls, `AE-GEN-0301`) | UV2 Lightmap (`>= 0.85`, `AE-GEN-0410`) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| First-Person Hero Weapons (`VX-4`, `Valkyrie`, `Aegis-01`, `Lattice Carbine`) | `hero` | `hero` | **20,000–30,000** | **120,000** | `0.5–25.0 m` *(inspect scale: note compact pistols <0.5 m use `prop` class or asset-override)* | **<= 4** *(target 2–3)* | `convex` (dropped item) | `true` (hero preset) |
| Hero Vehicles (`Armoured 4x4 Rover`, `Vanguard Convoy`, `Drop-Pod 09`) | `hero` | `hero` | **25,000–35,000** *(Rover)* / **18,000–25,000** *(trucks)* | **120,000** | `0.5–25.0 m` | **<= 4** | `convex` (`<= 16` hulls) | `true` |
| Bosses (`Ravager-04` 7 m, `Mire-Siren` 6 m, `Cryo-Goliath` 14 m, `Architect`) | `hero` | `hero` | **45,000–85,000** | **120,000** | `0.5–25.0 m` | **<= 4** | `convex` / hit capsules | `true` (static phase) |
| Player Characters, Named Cast (`Rook`, `Elena`, `Maya`, `Vex`), Factions (`Vanguard`, `Wraith`, `Scavengers`) | `character` | `character` | **25,000–45,000** *(body + 8 gear slots)* | **80,000** | `1.0–2.5 m` | **<= 4** | `capsule` | `false` |
| Wildlife & Standard Enemies (`Timber-Stalker`, `Goliath Boar`, `Spore-Hound`, `Loom Weaver`, `Bog Lurker`) | `character` | `character` | **12,000–25,000** | **80,000** | `1.0–2.5 m` *(small <1 m hounds/drones use `prop` size override)* | **<= 4** | `capsule` | `false` |
| Modular Base Pieces (3 m × 2.4 m walls, roofs, stairs, doors) & Landmarks | `environment` *(validates as `hero` or folder override)* | `environment` | **800–6,000** *(modular)* / **20,000–80,000** *(landmark chunks)* | **20,000** *(default)* / **120,000** *(hero)* | `0.05–4.0 m` *(prop)* / `0.5–25.0 m` *(hero)* | **<= 4** *(target 1–2)* | `box` / `convex` | **`true` (mandatory)** |
| Crafting Stations & Interactive Props (`Base Repair Core`, `Smelter`, `Gunsmith Table`, `Bio-Lab`, `Lore Drive`) | `prop` | `prop` | **2,500–8,000** | **20,000** | `0.05–4.0 m` | **<= 4** *(target 1–2)* | `box` | `false` (dynamic/vertex-lit) |
| Conifers, Ferns, Reeds, Hanging Forest Trees (`Douglas Fir`, `Sword Fern`, `Bulrush`) | `foliage` | `foliage` | **300–2,000** *(ferns/reeds)* / **4,500–7,500** *(hero Douglas Fir)* | **8,000** | `0.2–30.0 m` | **<= 2** *(bark + needle card)* | `none` (trunk capsule separate) | `false` |
| Diegetic World UI Meshes (Watch face, Tablet screen quad, Core status panel) | `ui` | `ui` | **50–500** | **2,000** | `0.01–1.0 m` | **1** | `none` | `false` |

> **Anti-Class-Inflation Rule (`docs/studio/roles/art-director.md`):** A large timberland boulder or shipping container is still a `prop` (`<= 20,000` tris) or modular `environment` piece, NOT a `hero` asset. Class inflation destroys frame budgets across an 8×8 km valley with 3×3 sectors loaded simultaneously.
>
> **Small Weapon & Creature Size-Band Exception:** `gameready`'s built-in `character` band is `1.0–2.5 m` and `hero` band is `0.5–25.0 m`. Assets legitimately outside those bands (e.g., `SK_WPN_Kestrel9` at `0.187 m`, `SK_CRTR_SporeHound` at `0.60 m`, `SM_PROP_Echo7Core` at `0.14 m`, `SM_SPIR_AnchorSpire` modular sections) MUST either validate under `prop` (`0.05–4.0 m`) or declare an explicit `assets[<path>]` override in `aether.rules.json` so `AE-GEN-0101` is never silently ignored.

---

## 4. Texel Density, Texture Resolution & Memory Budgets

### 4.1 Texel Density Guidance (Naughty Dog / Guerrilla / Chalany Distance Bands)

Aether validates `texture.max_px`, not texel density directly. Consistency across adjacent assets matters more than maximizing any single map.

Formula: `texture_edge_px ≈ target_px_per_m × UV_chart_metres` (rounded to nearest power of two, clamped to `texture.max_px` and cook tier cap; non-power-of-two triggers `AE-IMP-0403`).

| Proximity Band | Target Density | TARANIS Examples | Typical Chart / Map Size |
| --- | --- | --- | --- |
| **First-Person Viewmodel & Inspect** | **2048 px/m** | `VX-4` receiver, `Valkyrie DMR`, `ECHO-7 Core`, `Wrist Watch`, `Tactical Tablet`, gloved hands (0.02 m near clip orbit inspect) | 1.0–1.5 m unfolded shell → **2048–4096 px** |
| **Hero Close-Up & Characters** | **1024 px/m** | Player gear sets, `Rook`, `Elena`, `Wraith`, `Armoured 4x4 Rover` exterior, `Base Repair Core`, `Gunsmith Table` | 2.0–4.0 m unfolded → **2048–4096 px** |
| **Standard Environment & Modular Kit** | **512 px/m** | 3.0 m × 2.4 m Tier 1–4 walls, Hydro-Dam concrete trims, Logging Mill corrugated sheets, basalt cliffs, vehicles distant wrecks | 4.0 m tileable/trim → **2048 px** |
| **Macro Terrain & Distant Landmarks** | **256 px/m** | Exclusion Wall 12 m segments, Anchor Spire upper 300 m facade, far Caldera ridge rock, Glass Wastes macro dunes | 8.0 m tileable → **2048 px** |
| **HUD / Screen-Space UI** | **Screen-pixel native** | Visor icons, compass strip, inventory cards, tablet map overlays (target 1080p baseline, scale 75–150%) | **1024–2048 px** atlas *(4096 is cap, never default)* |

### 4.2 Class Texture Caps vs. Platform Cook Clamps

| Class / Platform Tier | Max Texture Edge | Compression | Approx. VRAM per Map (with Mips) | Notes |
| --- | --- | --- | --- | --- |
| `hero`, `character`, `ui`, `environment` (source cap) | **4096 px** | BC7 (Albedo/ORM), BC5 (Normal) | **~21.3 MB** (4096 BC7/BC5) | Decoder hard limit `16384 px` (`AE-IMP-0302`); never author 8K maps. |
| `prop`, `foliage`, `default` (source cap) | **2048 px** | BC7 (Albedo/ORM), BC5 (Normal) | **~5.3 MB** (2048 BC7/BC5) | Prefer trim sheets and shared biome atlases. |
| Cook: `pc_dx12_ultra`, `pc_vulkan_ultra`, `mac_apple_silicon`, `playstation5`, `playstation5_pro`, `xbox_series_x`, `pcvr_openxr_ultra` | **4096 px** | BC7 / BC5 | Tier VRAM `10,000–12,288 MB` | Primary TARANIS ship targets (PC Steam/Epic, PS5, Xbox Series X). |
| Cook: `pc_min_spec`, `xbox_series_s`, `switch2_docked`, `switch2_handheld`, `playstation_vr2` | **2048 px** | BC7 / BC5 | Tier VRAM `4,096–6,500 MB` | Secondary ship target (Xbox Series S, PC Min Spec). |
| Cook: `switch_docked`, `switch_handheld` | **1024 px** | BC7 / BC5 | Tier VRAM `1,800–2,048 MB` | ~1.33 MB per 1024 map with mips. |
| Cook: `server` | **0 px** | Stripped | 0 MB | Headless server pak strips textures and audio. |
| Cook: `meta_quest_3`, `apple_vision_pro` | **Unsupported** | — | — | `aether-cook` currently errors out (no ASTC encoder). |

### 4.3 Texture Set & Channel Packing Standard

Every PBR asset ships **three core maps** (plus optional Emissive or Height):

1. **`T_<Stem>` (Albedo / Base Color — sRGB, BC7):**
   - Strictly **delighted**: zero baked AO multiplied in, zero painted top-down skylight gradient. `aether-validate` (`AE-VAL-0305`) and `gameready` (`AE-GEN-0501`) compute Pearson correlation between albedo luminance and `normal.y`; `|r| >= 0.85` fails.
   - Mean sRGB byte strictly in **`[30, 240]`** (`AE-VAL-0301` / `AE-VAL-0302`). See calibrated dark swatches in [data/color-profiles.json](data/color-profiles.json) (`wraith_matte_black` `#232528`, `waste_black_dunes` `#1E2623`).
2. **`T_<Stem>_N` (Tangent-Space Normal — Linear, BC5):**
   - Author in **OpenGL (+Y green up)** to match glTF 2.0, `aether-render`'s visbuffer (`local = encoded * 2 - 1`), and `aether-artgen --convention opengl`.
   - When importing legacy DirectX/Unreal (-Y green) normal maps, use preset `normal_map` (`flip_green: true`, `compress: "bc5"`, `srgb: false`).
   - MikkTSpace tangent basis exported in glTF/GLB.
3. **`T_<Stem>_ORM` (Packed Material Map — Linear, BC7):**
   - **R:** Ambient Occlusion (`[0.0, 1.0]`, crevice cavities only — replaces baked AO in albedo).
   - **G:** Roughness (`[0.0, 1.0]`, MUST have real micro-variation; constant maps with variance `< 1e-6` fail `AE-VAL-0304`).
   - **B:** Metallic (binary `0.0` dielectric or `1.0` conductor within `± 0.1` tolerance; grey mid-metallic texels fail `AE-VAL-0303`).
4. **`T_<Stem>_E` (Emissive — Linear HDR, BC7, optional):**
   - Used ONLY for glowing elements (ECHO-7 cyan rings, Base Repair Core amber LEDs, Mire-Siren vocal sacs, Cryo-Goliath core, Aethelite veins, red beacons). Emissive uses an existing material slot (`<= 4` total).

---

## 5. LOD Chain & Topology Rules

### 5.1 Topology Hygiene

- **Watertight / Manifold (`AE-VAL-0401`, `AE-GEN-0202`):** Close open holes on solid props and modular blocks (cards/foliage and deliberate thin sheets excepted in review).
- **Zero Degenerate Triangles (`AE-VAL-0402`, `AE-GEN-0201`):** Hard Error on triangles with cross-product area `< 1e-12`.
- **Consistent Winding (`AE-GEN-0203`):** Flipped-normal ratio must stay `<= 0.05`.
- **UV2 Lightmap Channel (`AE-GEN-0410`):** Mandatory on `hero` and `environment` presets. Non-overlapping charts with shelf-pack quality `>= 0.85` (zero-area or self-overlapping UV2 charts are rejected and not shipped).

### 5.2 LOD Keep-Ratios (Not Screen Size!)

> **Critical Distinction (`docs/studio/budgets.json`):** Aether's `lods` arrays are **triangle keep-ratios** (`1.0, 0.5, 0.25, 0.125`), NOT Unreal Engine Screen Size fractions. Minimum LOD count for `aether-validate` is **3 levels** (`LOD0` + `_LOD1` + `_LOD2`, **`AE-VAL-0405`**). `simplify_mesh_lod` clamps ratios to `0.05..=1.0`.

| Asset Class | Import Preset `lods` (Triangle Keep-Ratios) | Authoring Review Screen-Fraction Guide (Non-Enforced) | Silhouette Preservation Contract |
| --- | --- | --- | --- |
| `hero` (Weapons, Rover, Bosses) | `[1.0, 0.5, 0.25, 0.125]` (4 levels) | `[1.0, 0.25, 0.10, 0.02]` | LOD1 keeps optic/rail/barrel/wheel silhouette intact; LOD2 collapses small bolts, rails, pouches; LOD3 keeps bounding silhouette and material splits. |
| `character` (Squad, NPCs, Wildlife) | `[1.0, 0.5, 0.25]` (3 levels) | `[1.0, 0.25, 0.08]` | Preserve head/helmet/NVG/backpack/weapon silhouette through LOD1; merge finger/pouch geo at LOD2 while keeping 100% Mixamo bone weights valid. |
| `prop` (Stations, Loot, Crates) | `[1.0, 0.5, 0.25]` (3 levels) | `[1.0, 0.20, 0.05]` | Preserve collision-matching outer hull; drop recessed screws/gauges at LOD1. |
| `environment` (Modular Pieces) | Preset `[1.0, 0.5]` → **add `_LOD2` (`0.25`)** to clear `AE-VAL-0405` | `[1.0, 0.25, 0.08]` | Never break 3.0 m × 2.4 m seam edge vertices across LODs so walls never crack apart at distance. |
| `foliage` (Trees, Ferns) | Preset `[1.0, 0.25]` → **add `_LOD2` (`0.125` cross-card/billboard)** to clear `AE-VAL-0405` | `[1.0, 0.18, 0.04]` | Preserve canopy mass silhouette; avoid alpha overdraw stacks on distant firs. |
| `ui` (Screen-space HUD) | `[]` (no LODs; scope rule in `aether.rules.json` for `ui/` folder) | — | Screen-space quads use `ui_texture` preset and stay out of `gameready`. |
| `aether-cook` default CLI | `--lods 1.0,0.75,0.5,0.25` | — | Used when cooker auto-generates LOD chains during packaging. |

---

## 6. Rigging, Skinning & Secondary Motion Standards

### 6.1 Humanoid Skeleton (`SK_CHAR_*`)

- **Bone Cap:** **<= 256 bones** (`AE-GEN-0601`). TARANIS character target: **75–110 deform bones** (leaving headroom for gear attachments, holstered rifles, and secondary chains).
- **Canonical Mixamo Coverage:** **>= 95%** (`20–21 / 21` body roles recognized by `aether_core::canonical_mixamo_role`; below `0.95` emits `AE-GEN-0602`).
  - Required 21 roles: `Hips`, `Spine`, `Spine1`, `Spine2`, `Neck`, `Head`, `LeftShoulder`, `LeftArm`, `LeftForeArm`, `LeftHand`, `RightShoulder`, `RightArm`, `RightForeArm`, `RightHand`, `LeftUpLeg`, `LeftLeg`, `LeftFoot`, `LeftToeBase`, `RightUpLeg`, `RightLeg`, `RightFoot`, `RightToeBase`.
- **Single Shared Skeleton:** Player male (`1.78 m`, range `1.62–1.94 m`) and female (`1.66 m`, range `1.52–1.84 m`) bases share one retargetable rig with height/muscle/weight/shoulder proportion scaling and 24 face blend/morph parameters (`bible/17` s15.1).
- **Skin Weights:**
  - **Zero unweighted vertices** (`AE-GEN-0603`).
  - **Maximum 4 bone influences per vertex**, normalized to sum `1.0` (hard match to `crates/aether-fbx` and GPU skinning).
- **Standard Equipment Sockets:** `socket_hand_r` (primary grip), `socket_hand_l` (foregrip/watch/tablet), `socket_head_nvg` (quad-tube flip mount), `socket_head_rail_l` (headlamp), `socket_back_pack` (pack + slung secondary rifle), `socket_thigh_r` (Kestrel-9 holster), `socket_chest_radio` (Squad Radio whip), `socket_hip_r` (medkit pouch / arrow quiver).

### 6.2 Creatures, Bosses, Weapons & Vehicles

- **Quadrupeds (`Timber-Stalker`, `Goliath Boar`, `Spore-Hound`, `Elk`):** Standard quadruped spine + 4-leg IK rig (`<= 90` bones), root bone at ground base center (`y = 0`).
- **Bosses (`Ravager-04`, `Mire-Siren`, `Cryo-Goliath`, `Architect`):** Hard-surface hydraulic/mechanical joints with dedicated damageable weak-point bone sockets (`socket_valve_01..04` on Ravager-04, `socket_sac_throat/shoulder` on Mire-Siren, `socket_core_exhaust` on Cryo-Goliath).
- **Firearms (`SK_WPN_*`):** Dedicated animated bones for `root`, `receiver`, `bolt_carrier`, `charging_handle`, `trigger`, `selector`, `mag_well`, `magazine`, `eject_port`, `muzzle`, `optic_rail`, `laser_rail_12` (12 o'clock top rail — **every laser beam originates here, parallel to barrel**), `light_rail_3` (3 o'clock right rail — Lumen-X flashlight), `underbarrel_rail_6`.
- **Vehicles (`SK_VEH_ArmoredRover`):** `chassis_root`, 4 independent suspension/wheel steering bones, 4 doors + rear door, `winch_anchor`, `roof_gun_pivot` (360° yaw) + `roof_gun_pitch` (-10° to +60°).

### 6.3 Jiggle & Secondary Physics Limits (`crates/aether-core/src/jiggle.rs`)

Used sparingly for radio whip antennas, scarf tails, bedroll straps, poncho hems, and hanging lattice cables:

- **Max chains per rig:** `32` (TARANIS target: `<= 6` per character)
- **Max bones per chain:** `64` (TARANIS target: `<= 6` per strap/antenna)
- **Max colliders:** `32`
- **Fixed sim step:** `60 Hz` (`0.0166667 s`), max `8` substeps/frame, max particle speed `12 m/s`, default stiffness `0.55`, damping `10.0`.
- **Animation Update LOD:** `60 Hz` (near/FP) → `30 Hz` (mid) → `15 Hz` (far).

---

## 7. Production Gate & Pipeline Runbook

Every shipped TARANIS asset walks this exact CLI chain before merge:

```powershell
# 1. Optional: generate or delight tileable PBR material from prompt/image using TARANIS style profile (PR #814)
aether-artgen material `
  --from "wet fractured Pacific Northwest basalt cliff rock, cold rain streaks" `
  --style docs/art/taranis/data/style-profiles/timberline.json `
  --out assets/materials/timberline `
  --name TIMB_WetBasalt `
  --convention opengl `
  --density 512 --meters 4.0 `
  --seed 2068 --json

# 2. Inspect incoming DCC export (no writes)
aether-asset inspect assets/weapons/SK_WPN_VX4Carbine.glb --json

# 3. Import with class preset (writes .aether.meta sidecar)
aether-asset import assets/weapons/SK_WPN_VX4Carbine.glb --preset hero --json

# 4. Run game-ready gate (dry check first, inspect JSON, then --apply)
aether-asset gameready assets/weapons/SK_WPN_VX4Carbine.glb --class hero --json
aether-asset gameready assets/weapons/SK_WPN_VX4Carbine.glb --class hero --apply --json

# 5. Incremental project validation (must exit 0 on changed set)
aether-asset validate . --changed-since origin/claude/engine-systems --json

# 6. Cook and verify target platform pak (DDC caches unchanged assets in .aether/ddc)
aether-cook --input assets --output build/pc_ultra --target pc_dx12_ultra --lods 1.0,0.75,0.5,0.25
aether-cook verify build/pc_ultra/cooked.apak
```

### Visual Regression Gate (`docs/pipeline/VISUAL_GATE.md`)

- **GPU Profile (`profiles.gpu`, TAA off, 512×288):** `mean ΔE <= 2.0`, `p99_abs_diff <= 3`, `MAE <= 1.0`, `SSIM >= 0.99`.
- **Software Fallback Profile (`profiles.software`):** `mean ΔE <= 12.0`, `p99_abs_diff <= 32`, `MAE <= 12.0`, `SSIM >= 0.90`.
- Negative control (`greybox_hero_roughness`, roughness `+0.3`) MUST fail the golden; never bless goldens (`AETHER_VISUAL_BLESS=1`) without visual art-director inspection of the captured `native_capture_png` frame.

---

## 8. Diagnostic Code Quick Reference

| Code | Severity | Source | Meaning & TARANIS Remediation |
| --- | --- | --- | --- |
| `AE-IMP-0001` | Error | Import | DRM/proprietary package (`.uasset`/`.unitypackage`). Re-export glTF/FBX from official DCC. |
| `AE-IMP-0302` | Error | Import | Texture exceeds `16384 px` decoder cap. Resize to class cap (`<= 4096`). |
| `AE-IMP-0403` | Warning | Import | Non-power-of-two texture for BC encode. Author power-of-two (`512/1024/2048/4096`). |
| `AE-VAL-0101` | Error | Validate | Stem fails `^(SM\|SK\|T\|M\|A\|VO)_[A-Za-z0-9_]+$`. Rename to TARANIS taxonomy. |
| `AE-VAL-0201` / `AE-GEN-0204` | Error | Validate / Gameready | Exceeds class triangle budget. Decimate or split modular kit; never inflate class to `hero`. |
| `AE-VAL-0202` | Error | Validate | Exceeds class `texture.max_px`. Resize or split into trim sheet. |
| `AE-VAL-0203` | Error | Validate | Exceeds `4` materials per mesh. Atlas trims; never add a 5th slot for emissive. |
| `AE-VAL-0301` / `AE-VAL-0302` | Warning | Validate | Albedo mean outside `[30, 240]` sRGB. Use calibrated swatches (e.g., Wraith `#232528`, Snow `#D6DEE6`). |
| `AE-VAL-0303` | Warning | Validate | Non-binary metalness outside `0.0/1.0 ± 0.1`. Snap masks cleanly; keep rust/paint `0.0`, bare metal `1.0`. |
| `AE-VAL-0304` | Warning | Validate | Constant/flat roughness map (variance `< 1e-6`). Add micro-wear/grime roughness variation. |
| `AE-VAL-0305` / `AE-GEN-0501` | Warning | Validate / Gameready | Baked lighting in albedo (`\|r\| >= 0.85` vs `normal.y`). Delight albedo; move AO to ORM R-channel. |
| `AE-VAL-0401` / `AE-GEN-0202` | Warning | Validate / Gameready | Non-manifold edges. Weld open borders on solid meshes. |
| `AE-VAL-0402` / `AE-GEN-0201` | Error | Validate / Gameready | Zero-area degenerate triangles (`< 1e-12`). Run `aether-asset fix --codes AE-VAL-0402`. |
| `AE-VAL-0403` / `AE-GEN-0101` | Error | Validate / Gameready | Scale outside `[0.01, 500] m` or class size band. Export in metres or declare folder/asset override. |
| `AE-VAL-0404` / `AE-GEN-0102` | Warning | Validate / Gameready | Wrong up axis. Export +Y up right-handed. |
| `AE-GEN-0103` | Warning | Gameready | Pivot not at base center. Move origin to XZ center, `Y = 0`. |
| `AE-VAL-0405` | Warning | Validate | Fewer than 3 LOD levels. Author `_LOD1`, `_LOD2` or run `generate_lods`. |
| `AE-GEN-0301` | Warning | Gameready | Missing convex collision hull (`<= 16` hulls). Run `build_collision`. |
| `AE-GEN-0410` | Error | Gameready | UV2 lightmap quality `< 0.85` on hero/environment. Unwrap clean non-overlapping UV2. |
| `AE-GEN-0601`–`0603` | Warning | Gameready | Rig >256 bones, Mixamo coverage `< 0.95`, or zero-weight vertices. Fix skinning before animation handoff. |
| `AE-ART-0101` / `AE-ART-0102` | Warning | `aether-artgen` | Tiling seam error `>= 0.04` or palette deviation above `max_deviation`. Adjust prompt/style or switch `tile` to `"hist"`. |
| `AE-REF-0001` | Error | Validate | Missing or escaping material/texture reference. Restore relative path inside project root. |
