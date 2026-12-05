# TARANIS — Master AAA Art Bible & Look-Dev Direction

**Title:** TARANIS *(codename of the buried lattice in-world: **AETHEL**; crystal: **Aethelite**)*  
**Engine Target:** Aether Runtime (`wgpu` PBR + EnvRadiance IBL + MirrorDepth SSR + BounceField GI + ContactShade + Froxel Volumetric Fog + Troy Sobotka AgX `CinemaPostConfig`)  
**Design Authority:** `Schill-Labs/taranis` (`bible/06_decisions_and_gaps.md` > `STORY_CANON.md` > `bible/09` > `bible/05` > `bible/01–04` > `bible/10–18`)  
**Machine-Readable Look-Dev Data:** [color-profiles.json](data/color-profiles.json) · [material-library.json](data/material-library.json) · [lighting-presets.json](data/lighting-presets.json) · [style-profile.json](data/style-profile.json) · [ASSET_PRODUCTION_SPECS.md](ASSET_PRODUCTION_SPECS.md)

> **Bible-as-Contract Rule (Naughty Dog GDC 2012 / Guerrilla Decima Process):** This document is not an inspirational mood board that expires after pre-production. Every visual claim below resolves to either a concrete physical reference, a measurable swatch in `data/color-profiles.json`, an automated gate in `aether-validate` / `gameready`, or a reviewable refusal rule. If a third-party reference demands a material or lighting trick forbidden by this bible, **the reference loses**.

---

## 1. Visual Pillars

Three enforceable style pillars govern every pixel in TARANIS. Each pillar defines what artists **MUST ADD** and what they **MUST REFUSE**.

### Pillar 1 — Weathered Tactical Utility, Never Clean Sci-Fi
- **Add:** Soaked Pacific Northwest timber, mud-caked Gorka canvas, parkerized gunmetal with silver chamfer wear, chipped industrial yellow hazard paint, bolted steel straps, concrete water streaks, frost rime, and field-repaired 2056 Coalition surplus. Everything shows 12 years of weather, salt, mud, soot, or frost.
- **Refuse:** Mirror chrome, glossy factory-new plastics, neon trim strips on human gear, glowing NVG objective lenses, decorative weapon skins/camo, holographic floating sci-fi menus, or sleek cyberpunk armour.

### Pillar 2 — Restrained Naturalism Punctuated by Narrative Signal Light
- **Add:** Desaturated Pacific Northwest conifer greens, wet volcanic basalt, slate concrete, pale tan desert glass, and muted wool/olive gear so that **high-saturation colour is hoarded exclusively for gameplay-critical narrative signals**: warm amber human refuge (`#E89B3C`), crimson human flares/hazards (`#E03A2E`), bruise-green acid rain (`#4A5D3F` / `#9BBF4A`), nocturnal Basin spores (`#6BCF8A`), AETHEL lattice cyan (`#3CE6F2`), and Spire purple lightning (`#8A5CFF`).
- **Refuse:** Rainbow biomes, hyper-saturated foliage, cyan LEDs on human gear or UI, purple lighting on player props, or gold trims anywhere outside the Architect Node and Loom Weavers.

### Pillar 3 — Oppressive Weather as Physical Architecture, Always Readable
- **Add:** Weather fronts that physically reshape visibility (`80 m` downpour, `35 m` acid squall, `15 m` whiteout blizzard, `20 m` sandstorm, `40 m` spore mist), coat surfaces in wet clearcoat/puddles/frost/grit, and carve silhouettes against the geostationary **Solstice Ring** (`#C9D6E3`) so nights remain readable without turning pitch black (`>= 4%` noon exposure floor).
- **Refuse:** Unreadable crushed-black nights, painted directional lighting or AO baked into diffuse albedos (`|r| >= 0.85` fails `AE-VAL-0305` / `AE-GEN-0501`), or ambiguous visual overlap between safe Torrential Downpours (plain grey) and lethal Category-4 Acid Squalls (bruise-green `#4A5D3F`).

---

## 2. Fantasy, World Tone & Narrative Grounding

- **Setting:** **Meridian Valley**, Pacific Northwest, Earth — **February 2068** (8 km × 8 km, 64 sectors `A1–H8`, 5 distinct biomes ringed by a 12 m concrete Exclusion Wall).
- **The Premise:** In 2051 Vanguard built the **Solstice Ring**, a geostationary orbital weather-control mirror array 40,000 km overhead anchored to Meridian Valley's deep geothermal Spire (`D1`). In 2055–56 deep drilling at Station Borealis (`H3`, 4,100 m depth) struck **AETHEL** — a buried lattice of carbon-black glass and living fibre. When a 2056 satellite war shattered 40% of the Ring, the lattice hijacked the surviving mirrors via the anchor tether and began hammering the valley with weaponized storms as an immune response. Twelve years later, the dead power grid switches back on. One to four civilian volunteers drop in inside **Drop-Pod 09** (`D8`) to locate Dr. Elena Vance's team and shut down the relays.
- **Emotional Tone:** Grounded, claustrophobic co-op survival thriller — **not** nihilistic grimdark and **not** glossy action heroism. The contrast between brutal, impersonal storms outside and the quiet warmth of a stove-lit timber cabin or Haven's amber oil-drum fire is the emotional spine of the game.
- **Tactile Realism Lock (`bible/06` s2):** Mud, rain, snow, and frost visibly coat weapons, gloves, and helmet visors, and can be wiped (`T`) or cleaned at the Gunsmith Table — purely visual craft, never tedious weapon-jam punishment. Nights are cold and dangerous yet always silhouette-readable. Base building across all four material tiers is a co-equal visual pillar alongside exploration and combat.
- **Five-Act Visual Escalation:**
  1. **Act I — Fractured Timberline (20 km²):** Drenched dark pines, wet mud, starter log cabin, rusted logging mill (`Ravager-04`).
  2. **Act II — Sunken Basin & Haven (12 km²):** Drowned grey concrete, knee-deep black water, nocturnal green spores (`Mire-Siren`), and Haven's warm underground bunker refuge.
  3. **Act III — Whiteout Caldera (14 km²):** Sub-arctic -50°C whiteout snow over black basalt, glowing orange lava cracks, iced brutalist relays (`Cryo-Goliath`), Station Borealis revelation.
  4. **Act IV — Glass Wastes (12 km²):** Sun-bleached 65°C operation-glass desert, pitted green-black trinitite dunes, rusted tank hulks, Vanguard charcoal FOBs, `Strike Team Wraith` at Perimeter Gate (`D2`).
  5. **Act V — Spire Core (6 km²):** 300 m tapering brutalist Anchor Spire, floating Hanging Forest pines, sideways rain, purple lightning, braided black-and-gold lattice caverns, `The Architect Node`.

---

## 3. References & Mood-Board Descriptions

### 3.1 Real-World, Cinematic & Architectural Touchstones

| Domain | Reference Touchstones | What to Extract | What to Refuse |
| --- | --- | --- | --- |
| **Atmosphere & Tension** | *Sicario* (Roger Deakins), *Children of Men*, *Arrival*, *Stalker* (Tarkovsky) | Overcast flat daylight, brutalist scale against mist, single warm practicals in damp concrete, restrained desaturated realism. | Orange-and-teal blockbuster grading, stylized neon noir. |
| **PNW Wilderness & Decay** | Olympic Peninsula Hoh Rainforest in February, *The Last of Us Part II* (Seattle wetness/overgrowth), Pacific Northwest logging mills | Waterlogged Douglas firs, sword ferns, Oregon beaked moss, persistent boot mud, water-streaked poured concrete, rusted corrugated tin. | Bright spring meadow greens, dry picturesque national-park sunshine. |
| **Volcanic Snow & Desert Glass** | Icelandic black-sand basalt snowfields (Krafla / Askja geothermal plants), Trinity test site **trinitite** glass crust, cold-war Arctic radar domes | Stark black volcanic scree cutting through pale blue-white snow; bubbly/pitted conchoidal green-black vitrified glass with tan sand edges (`bible/08` s14). | Mirror-smooth black plastic glass dunes, pristine ski-resort powder. |
| **Brutalist Infrastructure** | Concrete gravity dams (Hoover/Itaipu scale stepped down to 60 m × 400 m), Soviet/Cold War bunker blast doors, offshore drill rigs | Massive poured formwork seams, exposed rebar, stencilled industrial serials, caged tungsten bulkhead lamps, heavy steel wheel doors. | Clean futuristic white corridors, chamfered sci-fi panels. |
| **Tactical Gear & Firearms** | Real AR-15/M4 11.5" carbines (EOTech 552 hood, 3-o'clock weapon light, 12-o'clock PEQ laser), L3Harris GPNVG-18 quad-tube NVGs (dark glass objective lenses), Russian Gorka canvas smocks | Authentic ergonomics, mud flecks, heat-blued titanium suppressor patina, worn matte parkerizing, practical pouch layouts. | Glowing green/blue NVG fronts, rail-free sci-fi greebles, weapon camos. |
| **Buried Lattice (AETHEL)** | Carbon-fibre filament bundles fused into tree roots, basalt columnar honeycombs, fractured obsidian with oxidized dull-gold kintsugi-like plates | Uncanny geological-meets-engineered precision: cold braided carbon strands, cracked dull gold, slow cyan pulse (`#3CE6F2`). | Slimy alien chitin, pulsating organic tentacles, bright chrome sci-fi rings. |

### 3.2 Act & Biome Mood-Board Descriptions (Grounded in `Schill-Labs/taranis/bible/art/`)

1. **Act I — Fractured Timberline (`key_art_title`, `place_crash_site_alpha`, `place_player_cabin_storm`, `place_logging_mill_day`, `base_under_acid_squall`):**  
   Towering wet Douglas firs swallow the sky above rutted mud logging roads. At dusk (`Crash Site Alpha`, `D8`), a scorched blunt-cone capsule (`Drop-Pod 09`) lies torn on its side amid snapped pines, an orange strobe clicking across drenched ferns while a thin silver Solstice Ring arcs faintly through parting slate clouds. In the clearing, a 5 m × 4 m mossy log cabin glows through a single four-pane amber window, stove flue trailing smoke into heavy rain. When a Category-4 Acid Squall rolls in, the sky sickens to bruise-green (`#4A5D3F`), yellow-green drizzle hisses and fizzes on concrete puddles, and lightning snaps into a guyed copper arrestor rod while untreated Tier 1 planks buckle.
2. **Act II — Sunken Basin & Haven (`turn34_1`, `turn34_2`, `place_haven_entrance`, `place_flooded_metro_line2`, `place_sunken_extraction_pad`):**  
   Half-submerged concrete apartment blocks and rusted elevated walkways rise from knee-deep opaque black water (`#1E2A26`). A 60 m mossy gravity dam looms across the horizon, its crest lined with red beacons piercing grey-green fog. At night, soft green bioluminescent mist (`#6BCF8A`) floats knee-to-head high over still water as weapon lights slice glowing cones toward half-drowned subway tiles (`Metro Line 2`). Behind a reed-choked concrete outfall and a single amber caged lamp sits **Haven** (`A5`): rusted overhead pipes with red valve wheels, plywood shelters draped in warm string lights, survivors huddled in parkas around an oil-drum fire, gunsmith pegboards on the right, and leafy hydroponic racks bathing the left wall in horticultural purple LED light.
3. **Act III — Whiteout Caldera (`turn22_3`, `place_station_borealis`, `place_geothermal_relay`, `base_caldera_geothermal_bunker`, `turn35_3`):**  
   Jagged black basalt scree (`#2D3136`) erupts from wind-packed blue-white snow (`#D6DEE6`) at 600–1,450 m altitude. In a -50°C whiteout blizzard (15 m visibility), snow drives horizontally across frosted visor edges (`#C7E0F5`) while molten orange magma cracks (`#F06424`) and yellow sulfur steam vents hiss out of the bedrock. Iced grey prefabs huddle beneath a 40 m lattice drill tower at Station Borealis (`H3`), and at Relay 3 (`F3`) the 14 m four-legged `Cryo-Goliath` tears upward through shattered lake ice, its round cyan exhaust core burning through the snow wall.
4. **Act IV — Glass Wastes (`turn34_3`, `place_fob_hammer`, `place_fob_anvil`, `place_magnetic_spires`, `place_operation_glass_crater`, `place_perimeter_gate`):**  
   A bleached pale tan sky (`#D9CBA3`) beats down on a 12 km² plateau vitrified by 2057's Operation Glass. Cracked two-lane asphalt cuts through frozen wave-dunes of pitted green-black trinitite glass (`#1F3A2E` / `#1E2623`) rimmed with tan dust drifts. Rusted tank hulks sit half-sunk in glass beside rust-brown iron Magnetic Spires bristling with pinned scrap metal and electric arcs. On the horizon, charcoal Vanguard strongpoints (`FOB Hammer` & `FOB Anvil`) rise from stacked shipping containers and concrete blast slabs, leading north to the rain-slicked 12 m **Perimeter Gate** (`D2`), where matte-black `Strike Team Wraith` emerges through red hazard reflections with razor-thin green rifle lasers.
5. **Act V — Spire Core (`turn34_4`, `place_hanging_forest`, `place_orbital_tether_anchor`, `lattice_black_glass_hall`, `place_architect_chamber`):**  
   A 300 m square-section brutalist concrete tower tapers into violet-slate storm clouds (`#4B3F6B`), swept by white searchlights and punctuated by purple lightning (`#8A5CFF`). In the Hanging Forest (`E2`), whole 80-foot Douglas firs with root balls wrapped in cyan-veined carbon cables hover 30 feet in mid-air while rain falls sideways. Beneath the amber-striped blast gate lies a 60 m circular concrete shaft lit from below by a deep cyan glow, suspending the colossal black-strand-and-cracked-gold `Architect Node` above a plain steel ending console with three keyed switches.

### 3.3 Canonical Sheet Flaw Blacklist (Must NEVER Be Copied From Draft Concept Art)

Audited directly from `Schill-Labs/taranis/bible/05_concept_art_reference.md` and `bible/06_decisions_and_gaps.md`:
- **Solstice Ring:** Never draw the thick Saturn-like oval from `turn22_1` poster art or `ring_at_night` v1's black lump in the gap. In-game it is a **razor-thin pale silver line** (`ring_at_night_v2.jpg`) arcing east-to-west at 36° south with one clean ragged gap and a faint trailing sparkle of debris.
- **VX-4 Carbine:** Master ref is `turn41_1` top/bottom rows. Never copy `turn22_2` (second handguard where the stock belongs), `turn23_3` top view (fat cylinder stock), `turn41_1` row-2 right (missing stock/bare buffer tube), or `turn35_1` (wood-stock AK with sideways muzzle cylinder).
- **Strike Team Wraith:** Use `char_strike_team_wraith_v3.jpg` only. Never copy glowing green (`turn35_2`) or bright blue (`v2`) NVG front lenses, upside-down chevrons, lit chest tablets on Tinker, green ghillie on Valkyrie, or red crosses on Doc.
- **Vanguard Mercenaries:** Use `char_vanguard_mercenary_v2.jpg` (`#3B3F43` charcoal, two pale grey chevrons pointing UP). Never paint them pitch-black like Wraith, and keep Vanguard vehicles plain charcoal (not the olive/grey in `place_fob_hammer`).
- **Armoured 4x4 Rover:** Body shape = `turn36_2` enclosed matte-green 4-door station wagon with **no spare wheel on the rear door** (spare rides on roof rack). Roof gun = `vehicle_rover_roof_gun_v3.jpg` (never `v1`/`v2` boxy/pickup bodies or `prop_vehicle_bay` pickup).
- **Named Cast & Props:** Rook's burn scar and half-melted carrier sit on the **LEFT** side (`bible/06`, not the right chest in `char_rook.jpg`). Elena reads **mid-40s** (not 50) with **no readable gibberish text** on her patch. Scavenger shields carry **no readable words** ("ROAD" is an error). Artic Parkas are **grey-white** (`prop_special_suits.jpg`), never yellow-tan (`place_frozen_line`). Aethelite crystals rest **flat** on the ground. Exclusion Wall stencils read **"IQF"**, never gibberish. No boats for the player in Sunken Basin (`place_basin_medical_clinic` boat is an error — players wade).

---

## 4. Shape Language & Silhouette Rules

TARANIS maintains instant faction, biome, and gameplay readability across fog and distance through **three mutually exclusive shape vocabularies**:

| Vocabulary | Geometry & Edge Character | Assigned To | Readability Rule |
| --- | --- | --- | --- |
| **1. Utilitarian Human Brutalism** | Heavy 90°/45° rectilinear slabs, exposed structural beams, cylindrical drums/pipes, bolted brackets, modular `3.0 m × 2.4 m` cadence, crisp chamfers (`1–3 cm`) that catch sky specular. | Player bases (Tiers 1–4), Hydro-Dam, Haven, Relays, Exclusion Wall, Anchor Spire, Vanguard FOBs, vehicles, firearms. | Large primary masses read cleanly at `512 px/m`; small fasteners/bolts bake into normals so thin floating sub-pixel geo never shimmers at distance. |
| **2. Asymmetric Organic Wilderness** | Tapered vertical cones (Douglas firs), fractured basalt polyhedra, eroded mud contours, hunched predatory quadruped/amphibian anatomy with broken fur/callus silhouettes. | PNW forest, Caldera basalt, wildlife (`Timber-Stalker`, `Goliath Boar`, `Spore-Hound`), `Mire-Siren`. | Foliage reads as **unified silhouette mass** inside the `8,000` tri cap (`AE-VAL-0201`); predators carry distinct dorsal/head silhouettes (wolf muzzle & long legs vs. broad horned boar shoulder plate vs. hairless spine-mushroom hound). |
| **3. Uncanny Lattice Intrusion (AETHEL)** | Woven braided tension cables, hexagonal honeycomb black-glass columns, sharp faceted polyhedral gold plates, impossible vertical suspension/cantilever symmetry. | Buried lattice halls, tether cables, `Loom Weavers`, `Architect Node`, `Aethelite`, `Lattice Carbine`. | Never uses bolts, rivets, welds, or timber joinery. Where lattice meets nature (roots, rock), it **fuses cleanly through** the host geometry rather than sitting loosely on top. |

### Silhouette & Distance Contracts
- **50 m Night Silhouette Rule (`bible/15` s1.3):** A standing humanoid at 50 m in Ring-lit night must hold `>= 12%` luminance contrast against sky or terrain without lights. Avoid muddying character shoulders/helmets with oversized hanging cloth flaps that break the head-and-shoulders profile.
- **Hero Read at LOD0–LOD1:** Firearms, the Rover, and bosses preserve 100% of their iconic silhouette hooks (VX-4 boxy holographic hood + vertical foregrip + suppressor; Rover snorkel + roof rack + bull bar; Ravager-04 hunched shoulders + circular saw + 3-rod plasma cutter; Cryo-Goliath 4 splayed legs + conical drill) through LOD1.
- **4-Tier Base Building Visual Progression (`bible/09`):**
  - *Tier 1 (Rough Timber):* Round stacked mossy logs, uneven cut ends, rustic gable.
  - *Tier 2 (Resin-Timber):* Flat dark planks bound by dark riveted steel corner straps and cross-bracing.
  - *Tier 3 (Poured Concrete):* Monolithic chamfered concrete slabs, exposed formwork tie-holes, steel corner brackets, protruding rebar ends along eaves.
  - *Tier 4 (Titanium Composite):* Ribbed blast-door frame, flush riveted metal panels, heavy black elastomer gasket seals.

---

## 5. Material Language (PBR Calibration)

Full numerical ranges for all 25 material classes live in [data/material-library.json](data/material-library.json).

### 5.1 Non-Negotiable PBR Laws (Frostbite / Lagarde + Aether Gates)

1. **Exact Piecewise Linear Calibration:** Every swatch in `data/color-profiles.json` converts sRGB to linear via exact IEC 61966-2-1 (`c/12.92` for `c <= 0.04045`, `((c+0.055)/1.055)^2.4` above) — never a `pow(2.2)` shortcut, which mis-calibrates dark charcoal/basalt/gunmetal values.
2. **Dielectric Albedo Window (`[30, 240]` sRGB — `AE-VAL-0301` / `AE-VAL-0302`):**
   - No world surface albedo may average below `30` sRGB (`~0.013` linear) or above `240` sRGB (`~0.871` linear).
   - **Canonical Calibrations:** Draft text `#111214` (Wraith matte black, mean `18.3`) is calibrated to **`#232528`** (mean `37.3`), preserving a full 24-byte drop darker than Vanguard charcoal **`#3B3F43`** (mean `61.7`) so Wraith unambiguously reads as the sole all-black unit while passing `AE-VAL-0301`. Draft `#0E1512` (Black Glass Dunes, mean `17.0`) is calibrated to **`#1E2623`** (mean `34.3`) paired with `clearcoat = 0.85` and `roughness = 0.10–0.36` so sky reflections deliver deep obsidian-green sheen legally. Caldera Snow **`#D6DEE6`** (mean `222.0`) sits safely below `240`, protecting AgX highlight headroom.
3. **Binary Metalness (`0.0` or `1.0 ± 0.1` — `AE-VAL-0303`):**
   - Raw metals (steel, titanium, brass, copper wiring, Architect dull gold) are `1.0` with high linear reflectance; oxides, paint, rust, mud, and dust sitting on metal are `0.0` dielectric masked cleanly with tight transitions (1–2 px), never smeared mid-grey `0.5` values.
4. **Non-Flat Roughness (`variance > 1e-6` — `AE-VAL-0304`):**
   - Roughness carries the visual storytelling of wear: oily receiver flats (`0.26`), dusty matte stocks (`0.72`), damp concrete pores (`0.70–0.96`), slick puddle troughs (`0.08`). Constant single-value roughness maps fail automated validation.
5. **Strictly Delighted Albedos (`|r| < 0.85` — `AE-VAL-0305` / `AE-GEN-0501`):**
   - Zero baked shadows, zero skylight top-to-bottom gradients, zero AO multiplied into base colour. All crevice darkening belongs in the `_ORM` Red channel (`ContactShade` handles screen-space contact cavities at runtime).
6. **Aether Multi-Lobe BSDF Assignments (`SubstrateBxdfModel` & `MaterialExtras`):**
   - `CharlieCloth` (`sheen_strength: 0.38`, `detail_bump: 0.28`): Gorka canvas, rain shells, Cordura plate carriers, snow parkas.
   - `SubsurfaceSkin` (`sss_strength: 0.65`, `sss_radius_mm: 1.8`, Jimenez SSSS): Human faces/hands across all 12 skin swatches.
   - `MarschnerHair` (`hair_strength: 0.72`): Wet matted wolf/boar fur and human hair.
   - `Clearcoat` (`clearcoat: 0.32–0.92`): Resin planks, wet asphalt puddles, trinitite glass dunes, Mire-Siren mucus hide, Aethelite crystals, glacier ice.
   - `AnisotropicMetal`: Brushed titanium plates, parkerized receivers, cracked dull-gold Architect armour.
   - `ThinFilmIridescent`: Heat-stained Titanium Tactical Suppressor and Aegis-01 parallel rails (`360–520 nm` straw-to-blue thermal temper).

### 5.2 Dynamic Weathering & Surface Response Rules

Driven by `WeatherRenderState` (`wetness`, `puddle_level`, `snow_coverage`) and biome masks:
- **Rain / Wetness (`wetness -> 1.0`):** Porous dielectrics (timber, concrete, basalt, mud, cloth) darken linear diffuse albedo by `35–48%` due to internal light trapping, while surface roughness drops toward `0.08–0.22` with a dielectric water clearcoat (`IOR 1.333`). Non-porous metals retain albedo and tighten specular highlights.
- **Category-4 Acid Squall:** Bare steel blooms orange rust speckles; vehicle/machinery paint blisters and dulls; limestone/concrete puddles bubble and fizz (`bible/08` s12); polymers stay visually unaffected; untreated visors accumulate a `#4A5D3F` caustic haze (`5%` per 30 s, cap `40%`).
- **Blizzard / Frost (`snow_coverage -> 1.0`):** Upward-facing normals (`dot(N, +Y) > 0.55`) accumulate `#D6DEE6` wind-packed rime; ice forms on metal piping, drill towers, and visor corners (`#C7E0F5`).
- **Glass Wastes Grit:** Leeward edges of vehicles, boots, and FOB walls collect tan glass dust (`#B8A582`, high roughness `0.85–0.95`), contrasting sharply with glossy pitted green-black glass (`#1F3A2E`, roughness `0.10–0.36`).

---

## 6. Colour Script per Act & Biome

### 6.1 The World Colour Ownership Law (Strict)

| Hue Family | Exclusive Owner | Strictly Forbidden On |
| --- | --- | --- |
| **Cyan (`#3CE6F2`)** | AETHEL buried lattice, ECHO-7 Core rings, Aethelite crystal, Quantum Cells, Cryo-Goliath core, Architect shaft uplight, Ending 3 Lattice Carbine. | Human UI/HUD, human lamps, player cosmetics/armour, Vanguard/Wraith tech. |
| **Purple (`#8A5CFF` / `#4B3F6B`)** | Spire Core lightning & gravity anomalies *(soft interior horticultural grow LEDs `#8E4AD6` inside Haven only)*. | Player HUD, outdoor human signage, biomes I–IV exteriors. |
| **Dull Gold (`#9E8248`)** | Architect Node, Loom Weavers, tether collars, Ending 3 Lattice Carbine. | Player clothing/weapons/cosmetics, UI accents, Vanguard/Coalition gear. |
| **Yellow-Green (`#4A5D3F` / `#9BBF4A` / `#6BCF8A`)** | Category-4 Acid Squall sky/rain and Sunken Basin nocturnal Spore Mist / Mire-Siren vocal sacs. | Normal Torrential Downpours (must be flat grey `#5E686C`), UI/HUD. |
| **Warm Amber (`#E89B3C`) & Crimson (`#E03A2E`)** | Human refuge (fire, stoves, caged Haven lamps, Base Repair Core LEDs) and human danger (road flares, dam crest & perimeter beacons, critical UI). | Lattice/Architect surfaces. |
| **Pale Blue-Grey, Ice-White, Sand, Sage** | Visor HUD, squad pings, build ghost outlines, structural stability overlay. | — |

### 6.2 Five-Act Chromatic Arc & Grading (`CinemaPostConfig` + Troy Sobotka AgX)

All biome colour grading runs **upstream of Aether's Troy Sobotka AgX filmic tone mapper** in scene-linear space (see `color_grade_luts` in [data/color-profiles.json](data/color-profiles.json)). AgX's inset matrix and sigmoid roll-off prevent bright emissives (cyan cores, lava cracks, purple bolts, flares) from clipping into garish neon or shifting hue.

| Act / Biome | Dominant Ground / Env Swatches | Sky Range (Day → Dusk → Night → Signature Storm) | Signature Signal Accent | AgX Grade Character (`CinemaPostConfig`) |
| --- | --- | --- | --- | --- |
| **Act I — Fractured Timberline** | Wet Basalt `#3B3E42`, Pine Duff `#4A3E33`, Conifer `#2E3D31`, Pine Log `#6E5742`, Mill Rust `#7B4433` | `#7E8B8F` → `#4B4F5C` → `#1A2230` → Downpour `#5E686C` / Acid `#4A5D3F` | Cabin Amber `#E89B3C`, Flare Crimson `#E03A2E`, Acid `#9BBF4A` | Cool slate (`temp -0.12`, `sat 0.90`, `agx_punch 1.08`); Acid override pushes `tint -0.26` bruise-green. |
| **Act II — Sunken Basin & Haven** | Black Water `#1E2A26`, Streaked Dam `#6C726D`, Reeds `#5D6145`, Metro Tile `#B8BEB9`, Haven Concrete `#5C5B58` | `#7F9488` → `#46564F` → `#14201C` → Downpour `#59706A` / Spore `#6BCF8A` | Dam Red Beacons `#E03A2E`, Spore Mist `#6BCF8A`, Haven Amber `#E89B3C` + Grow LED `#8E4AD6` | Humid verdigris (`tint -0.14`, `sat 0.88`) outdoors; Haven flips warm (`temp +0.18`, `sat 0.95`) for sanctuary relief. |
| **Act III — Whiteout Caldera** | Packed Snow `#D6DEE6`, Black Basalt `#2D3136`, Glacier Ice `#7CA3B8`, Sulfur `#B8A84E`, Goliath Rust `#964F31` | `#B4C2CE` → `#55627A` → `#151C2B` → Whiteout `#E1E7EE` | Molten Lava `#F06424`, Relay Amber `#E89B3C`, Cryo-Goliath Cyan `#3CE6F2` | Sub-arctic steel (`temp -0.24`, `sat 0.86`, high `bloom_threshold 1.25` to protect snow). |
| **Act IV — Glass Wastes** | Fused Glass `#1F3A2E`, Black Dunes `#1E2623`, Salt Pan `#C8CCC0`, Dust `#B8A582`, Concrete T3 `#7D7B74`, Vanguard `#3B3F43` | `#D9CBA3` → `#B8714F` → `#101820` → Sandstorm `#B5946A` / Heat Dome `#EDE4CC` | Wraith Laser Green `#4AE062`, Perimeter Red `#E03A2E`, Magnetic Arcs | Bleached dry heat (`temp +0.26`, `sat 0.84`, `contrast 1.10`, `clarity 0.28`, `bloom_threshold 1.35`). |
| **Act V — Spire Core** | Brutalist Concrete `#575960`, Wet Asphalt `#2E3034`, Lattice Carbon `#202429`, Cracked Gold `#9E8248`, Copper Fern `#4F6B60` | `#6F6A86` → `#3B3354` → `#120F1E` → Gravity Anomaly `#4B3F6B` | Purple Lightning `#8A5CFF`, Lattice Cyan `#3CE6F2`, White Searchlights | Charged electromagnetic dread (`temp -0.18`, `tint +0.18`, `agx_punch 1.16`, `anamorphic 0.20`, `chroma 0.0022`). |

---

## 7. Lighting Language

All 15 lighting look presets with exact `AtmosphereConfig`, `WeatherRenderState`, `VolumetricCloudsConfig`, and `CinemaPostConfig` values live in [data/lighting-presets.json](data/lighting-presets.json).

### 7.1 Time-of-Day & Celestial Geometry (Meridian Valley, 47°N, Feb 2068)
- **45-Minute Day Cycle (`bible/15` s1.1):** 30 real minutes daylight (`Dawn 05:00–07:00` 2.5 min, `Day 07:00–17:00` 25 min, `Dusk 17:00–19:00` 2.5 min) + 15 real minutes night (`19:00–05:00`). Sunrise `06:00`, sunset `18:00`. Campaign opens at `18:15` deep dusk in rain at Crash Site Alpha (`D8`) with a waxing gibbous moon.
- **February Solar Arc:** Sun peaks at **33° elevation due south** at noon.
- **The Solstice Ring (`#C9D6E3`):** Geostationary at 40,000 km; arcs east-to-west across the southern sky peaking at **36° elevation due south** (3° above February noon sun; momentarily hidden in solar glare for ~3 real minutes around noon). At night it shines cold silver, casting soft blue-silver rim highlights and long razor streaks across wet asphalt, black water, glass, and snow. During equinox shadow nights (days `23–37` and `209–223`, `23:00–01:00`), Earth's shadow dims the Ring to 60% brightness while keeping the readable night floor intact.

### 7.2 Readable Nights Contract (Hard Look-Dev Law)
- **Never a Black Screen (`bible/06` s2 & `bible/15` s1.3):** Outdoor ambient exposure NEVER falls below **4% of noon exposure** under any weather front (`min_ev100 = -3.5` in `lut_readable_night_ring`).
- **Light Share Budget:** Clear noon `100%` (~92,000–110,000 lux in Glass Wastes), Overcast PNW noon `60%` (~18,000 lux), Dusk `12%`, Ring-lit night `4%` Ring + `0–6%` Moon (8-day cycle, `#9FB4D0`) + sky bounce.
- **Ground & Silhouette Floor:** Terrain steps and water edges remain legible without a flashlight to `15 m`; standing humanoids hold `>= 12%` contrast against sky/terrain at `50 m`. Flashlights (`Lumen-X`, `1200 lm`, `28°` cone, `65 m`) and quad-tube NVGs (`120 m` clear night, `40 m` fog/rain) confer tactical dominance without rendering lightless play unplayable.

### 7.3 Eye Adaptation, Fog & Local Dynamic Light Discipline
- **Eye Adaptation (`CinemaPostConfig` 64-bin log-luminance histogram):** Brightening (dark bunker → sunlit Caldera snow) produces ~`1.5 s` white glare (`adapt_speed_up = 3.0–3.5`); darkening (bright day → unlit cave/metro) takes `3–4 s` (`adapt_speed_down = 1.0–1.5`) before settling on the readable floor.
- **Unified Froxel Volumetric Extinction (`froxel_fog.rs` & `weather_fronts.rs`):** Both AI vision caps and GPU 160×90×128 froxel fog evaluate `sigma_t = ln(10) / visibility_m` (90% opacity at `visibility_m`). Up to `128` local point/spot lights inject into the froxel grid so `Lumen-X` flashlights, road flares, and Rover headlights carve crisp physical light shafts through rain, mist, spores, and blizzards.
- **Dynamic Light Caps per Platform Tier:**
  - `pc_dx12_ultra` / `pc_vulkan_ultra` / `playstation5_pro`: `4096`
  - `playstation5` / `xbox_series_x`: `2048`
  - `xbox_series_s` / `switch2_docked`: `1024`
  - `pc_min_spec` / `switch2_handheld`: `512`
  - `switch_docked`: `128` · `switch_handheld`: `64`
  - **TARANIS Sector Default Target:** Keep default authored practicals + active combat lights **`<= 32` per sector** (`bible/17` s8.4 shadow budget) so Haven (`<= 24` local lights), bases, and boss arenas light cleanly across all tiers without dropping gameplay beacons.

---

## 8. VFX Language

VFX in TARANIS is grounded, physical, and strictly budgeted (`1` material per effect, `<=` tier light cap at peak, tight alpha quads to minimize overdraw; run via `native_gpu_particles`, `weather_render.rs`, and `post.rs` decals — never `vfx_latch`).

### 8.1 Weather & Atmospheric VFX
- **10-Minute Storm Warning:** Cloud wall deepens to bruise-purple (`#463C52`), directional light shifts greenish-yellow (`#9EA668`, except plain Downpour which stays neutral grey), Solstice Ring disappears behind clouds, wind bends conifer branches and blows embers/smoke laterally.
- **Precipitation (`WeatherRenderState::precipitation_kind`, `16,384` roof-occluded GPU particles):**
  - `rain` (Downpour): Plain neutral grey streaks, puddle ripples, eave/needle drips, zero green tint.
  - `corrosive_rain` (Cat-4 Acid Squall): Yellow-green (`#9BBF4A`) driven streaks, fine caustic fizz/bubbles on concrete puddles, rapid rust bloom on exposed steel (per `bible/08` s12: keep subtle caustic mist/hiss on metal, avoid thick white movie steam on wet wood).
  - `snow` (Whiteout Blizzard): Horizontal wind-driven flakes, blowing ridge spindrift, filling footprints.
  - `sand_ash` (Sandstorm): 100 m advancing ochre grit wall (`#B5946A`), low-altitude glass dust ribbons, heat-shimmer distortion in Heat Domes.
  - `mist` (Basin Spore Cloud): Slow rising knee-to-head bioluminescent green motes (`#6BCF8A`) clinging over black water.
- **Gravity Anomaly & Lightning (`LightningBoltDesc`):** Floating pines/boulders rise `4 m` during 3 s pulses; sideways rain sheets; forked purple bolts (`#8A5CFF`) in Spire Core vs. cold white bolts in Timberline/Omega storms (respecting photosensitive flash limiter).

### 8.2 Tactical Combat & Visor VFX
- **Green Visible Weapon Lasers (`#4AE062`):** Razor-thin `~1 mrad` divergence line originating strictly at the **12 o'clock top rail** (`laser_rail_12`) parallel to the barrel. **Visible as a beam ONLY inside rain, mist, fog, spores, or dust** (`bible/08` s7); in clear air, only the small target dot appears. Never emit beams from receivers, optics, hands, or chests.
- **Muzzle Flashes (`bible/17` s1.3):** Slotted flash hider = 15 cm 3–4-lobe orange-white flash (`40 ms`, hidden at night); Compensator = 30 cm wide side flash; Bare muzzle = 35 cm round; Suppressor = `< 5 cm` dull glow; M870 Shotgun = 80 cm orange cone; Aegis-01 Railgun = zero fire, crisp blue-white electric arc along bare steel rails + muzzle shock ring; Lattice Carbine = tight cyan bolt (`#3CE6F2`, zero drop).
- **Hot Brass & Impacts:** Uncoloured calibre-sized brass clinks on concrete, thuds in mud, emits a subtle micro-puff in puddles. Concrete impacts kick choking white dust + rebar sparks; vitrified glass throws green-black shards; Spore-Hound death releases a 4 m, 2 s green spore burst.
- **Helmet Visor Shader Stack (`bible/14` s3):**
  - Rain droplets refract scene light and streak diagonally while sprinting (`T` gloved wipe clears 95% in `0.6 s`; dirty glove smears fade over `8 s`).
  - Acid droplets tint `#4A5D3F` (15% alpha) and etch permanent haze on untreated visors until resin-repaired at Bench T1.
  - Frost ferns (`#C7E0F5`) creep inward below `35°C` core temp; ice needles form in corners at `-40°C` (`Hold T 1.2 s` scrapes clear; stove/Rover cabin defrosts in `8 s`).
  - Breath fog blooms rhythmically on lower edge below `5°C`.
  - Spiderweb cracks track helmet durability (`>66%` clean, `66–33%` hairline, `33–10%` web, `<10%` heavy web) catching `+30%` flashlight glare.
  - Gas mask adds a subtle `12%` dark round lens vignette under the visor rim.

---

## 9. UI & Typography Direction

All UI/HUD hexes and verified contrast ratios live in [data/color-profiles.json](data/color-profiles.json) (`ui_hud_default` and accessibility remaps).

### 9.1 Visor Framing & Minimal Auto-Fading HUD
- **Helmet Visor Rim:** Thin matte-black rounded bezel (`2.5%` screen height on sides, `6%` corner radius). All HUD elements stay inside a **`4%` screen-edge safe margin**. Raising the visor (`U`) inside safe zones removes visor shaders and HUD entirely.
- **Minimalism Law:** No mini-map, no hunger/thirst bars, no idle stamina bar, no numeric HP readout, no storm countdown number on HUD.
  - **Top Centre (`y 3.5%`, `38%` wide, `36 px` high at 1080p):** Thin 180° bearing compass (`#E6EAEC` at 70%, centre mark 100%, 5° ticks, cardinal letters, quest diamonds, squad/danger pings). Flickers ±15° inside magnetic pockets (`C3`, `E1`).
  - **Bottom Right (`x 95.5%`, `y 94%`):** `mag / reserve` (`20 / 80`) in thin crisp numerals (`34 px` at 1080p, `#E6EAEC`; `<=25%` amber `#E3B15A`; empty `#D9453B`), with `14 px` fire-mode/light/laser glyphs (`#8F9AA0`) above.
  - **Bottom Left (`x 4%`, `y 94%`):** `160 × 3 px` minimalist health bar (`#E6EAEC`, `<30 HP` `#D9453B`, `20%` white track) with pulsing 1 Hz bleeding droplet (`#C8453B`).
  - **Centre:** `2 px` hip-fire dot (off when holstered or ADS), `28 px`-radius thin stamina arc (shown only while `<100%` or sprinting), interaction prompt (`8%` below crosshair), action fill ring (`2.5 s` bandage / `3.0 s` medkit & revive).
- **Auto-Fade Cadence:** Elements fade in `0.15–0.30 s`, hold `1.5–6.0 s` after trigger, and fade out `0.4–1.5 s` during Explore; compass stays at `60%` and ammo persists during Alert/Combat.

### 9.2 Diegetic Devices & Build-Mode Overlays
- **Wrist Watch (Hold `Y`):** Rugged backlit OLED on left wrist showing clock, core temp (`#E3B15A <36°C`, `#D9453B <34°C`), heart rate, bearing, barometer storm countdown (`<=10 min`), active buff durations, Base Repair Core green integrity bar (`<=40 m`), and radiation Geiger readout **only inside radiation pockets**. Never shows hydration/calories.
- **Tactical Tablet Map (`M`):** Physical rain-spattered 8-inch rugged tablet held in left hand (`#13221C` screen, `#C6E3D2` crisp phosphor contours & `A1–H8` grid). Casts real green-white spill light onto player chest/hands (`12 m` day / `35 m` night AI visibility; Stealth Mode dims to `20%`). Fog of war renders Unknown as grey survey paper, Seen as monochrome grey roads/names, Visited in full colour.
- **Build-Mode Ghost & Stability Overlay (`Hold B`):**
  - Valid snapped piece: translucent pale blue fill (`#A9CDE8` at 45%) + `2 px` edge (`#D6E6F2`; dashed when free-placed).
  - Unfunded valid ghost: hollow amber outline (`#E3B15A`).
  - Unsupported / blocked: crimson outline & fill (`#D9453B`).
  - Stability reach tiers: `>50%` spare `#8FB8D8` → `25–50%` `#A8CF9A` → `<25%` `#E3CE8F` → At-limit `#E8A9A0` → Unsupported `#D9453B`.

### 9.3 Typography & Localization Scale
- **Primary HUD / Technical Numerals:** Clean condensed neo-grotesque / tabular sans-serif (e.g., *DIN Next / Barlow Semi Condensed / Bahnschrift* aesthetic) with **tabular lining figures** (`0–9` fixed width) so ammo counters, bearings, and watch telemetry never jitter horizontally.
- **Body / Menus / Subtitles:** High x-height humanist/neo-grotesque sans-serif (*Inter / IBM Plex Sans* class) with open apertures for legibility at `720p` handheld and `1080p`–`4K` displays.
- **Diegetic Serials / Stencils:** Industrial stencil / monospace (*JetBrains Mono / DIN Stencil* class) for lore drives, IQF crates, and Station Borealis terminals.
- **1080p Base Sizes (scales `75%–150%`):** Ammo `34 px` Light/Regular · Titles `28 px` Medium · Subtitles `28 px` (M default, S/M/L/XL options, max 2 lines × 42 chars on `#000000` 60% scrim) · Body/Cards `18 px` · Compass/Glyphs `14–16 px`.
- **11-Language Launch Budget (`bible/14` s10.15):** EN, FR, DE, ES, PT-BR, IT, PL, RU, ZH-Hans, JA, KO. Every button, toast, and card layout accommodates **140% horizontal text expansion** with clean two-line wrapping and full CJK/Cyrillic glyph fallback.

---

## 10. Character, Creature, Environment & Prop Design Guidelines

### 10.1 Player Squad, Named Cast & Faction IFF Separation

| Group / Character | Height / Build | Silhouette & Key Garments | Primary Swatch Separation | Strict Rules |
| --- | --- | --- | --- | --- |
| **Player Squad (Tiers 1–3)** | Male `1.78 m` (`1.62–1.94`), Female `1.66 m` (`1.52–1.84`) | T1: beanie, blue-grey plaid flannel, olive chest rig. T2: olive high-cut helmet, clear black-rimmed visor, dark grey-black rain shell (`#2A2F31`), olive plate carrier & 60 L pack. T3: Alpine White snow parka (`#C4CCD2`), quad-tube NVG (dark lenses). | Surplus Black `#2A2F31` + Olive `#4B543D` | Cosmetics tint jacket/rig/helmet ONLY (8 colours, 10 camos, 16 patches). **Zero weapon camos.** No player cosmetic may mimic Wraith all-black + badge, Vanguard charcoal + badge, IQF stencil, gold, or glowing cyan. |
| **Rook (Kaelen Mercer)** | Late 40s, `1.85 m`, `96 kg`, broad | Short greying dark hair, cropped beard, burn scar on **left** neck/jaw, olive Gorka with grey shoulders, scarred/half-melted **left** plate carrier with scraped-off badge, Kestrel-9 on right thigh. | Olive `#4B543D` + weathered soot | Burn damage MUST sit on **left** (fixes `char_rook.jpg` error). |
| **Dr. Elena Vance** | Mid-40s, `1.70 m`, `58 kg`, lean | Dark hair streaked grey tied back, split lip when rescued, grey insulated tech jacket, faded broken-ring shoulder patch, tool pouch, scarf. | Muted cool grey | Draw age ~45 (not 50); no gibberish patch text. |
| **Maya** | 14, `1.55 m`, `42 kg`, thin | Short dark hair, oversized adult olive parka with rolled sleeves, grey scarf, satchel + hand lamp. | Olive parka + muted scarf | Kowalski's daughter (born 2054, `STORY_CANON.md`). |
| **Vex & Glass-Scavengers** | Vex: 40s, `1.78 m`, `82 kg`, shaved head, goggles pushed up | Faded olive flight suit / salvage military gear wrapped in sand scarves (`#A89574`), dark goggles, wire-tied green-black glass shard on left shoulder; AK-101, M870, machete + blank road-sign shield. | Sand `#A89574` over faded olive | Road-sign shields MUST have **no readable text**. |
| **Vanguard Mercenaries** | `~1.80 m` | **Charcoal grey** (`#3B3F43`) Kevlar T3 armour & helmet (clear visor UP), grey balaclava, pale grey shield badge with **two chevrons pointing UP**, helmet rank bars (0/1/2), VX-4 / V-9 / Ranger. | Charcoal `#3B3F43` + Grey Badge `#A7B0B5` | Clearly lighter than Wraith; vehicles plain charcoal. |
| **Strike Team Wraith** | Valkyrie `1.72`, Bulwark `1.95` (`130 kg` kitted), Tinker `1.66`, Doc `1.80` | **ONLY all-black unit** (`#232528` calibrated PBR matte black), quad-tube NVG down with **dark glass lenses**, same 2-chevron-up badge, green visible lasers. Valkyrie: DMR + black scrim; Bulwark: heavy rating-5 shield + Bastion SAW (black ammo box); Tinker: 4 back drones + unlit chest tablet; Doc: medic pack (grey tape, no red cross) + stim-dart launcher. | Calibrated Matte Black `#232528` | Zero glowing NVG lenses, zero red crosses, zero lit screens, zero green ghillie. |
| **Haven Residents & IQF Relics** | Ages 8–70 | Haven: civilian parkas/wool/scarves, zero insignia; gate watchers sling bolt rifles. IQF: 2056 faded olive wrecks (`#5C6550`) with crisp white `"IQF"` stencil (`#CED4CE`). | Warm muted civilian wool / Faded IQF olive | Marcus Vance is **voice-only** (never modelled). |

### 10.2 Creatures, Machines & Boss Weak-Point Visual Language

Every armoured enemy or boss uses **value + colour + silhouette contrast** to telegraph its weak point (`3–5×` ammo reward):

| Entity | Size & Silhouette | Surface Palette | Visual Weak-Point Telegraph |
| --- | --- | --- | --- |
| **Timber-Stalker** *(+ Albino / Ice Alpha)* | `0.90 m` shoulder (`1.0 m` alphas), `75 kg`, lean long-legged wolf | Soaked matted grey-brown fur (`#59544C`), bare scarred patches, pale reflective eyes (Ice Alpha: snow-clotted fur + jaw icicles) | Head/neck (`×2.5`); pale eyes catch Ring/flashlight rim; flares trigger clear recoil/scatter. |
| **Goliath Boar** | `1.2 m` shoulder, `300 kg`, heavy wedge forequarters | Cracked mud-and-callus shoulder carapace with dark lattice filament ridges, yellow tusks, soft dark-bristled flanks | Exposed soft flanks (`×2.0`) when stunned after hitting walls; 1.5 s hoof-scrape charge telegraph. |
| **Spore-Hound** | `0.60 m` shoulder, hairless eyeless canine | Pale pinkish-grey hairless skin, smooth eyeless brow, large ears, pale spine mushrooms | Glowing green ribcage (`#6BCF8A`, `×2.0`) visible through thin skin; 4 m spore burst on death. |
| **Bog Lurker** | `~2.5–3.0 m` long giant mutated salamander | Mottled olive slick amphibian hide, vivid red external gill frills | Exposed throat beneath crimson gill frills (`×2.0`). |
| **Loom Weaver** | `2.5 m` four-limbed wall-crawler | Braided carbon-black strands (`#202429`), cracked dull-gold carapace plates (`#9E8248`) | Pulsing central cyan chest core (`#3CE6F2`, `×2.5`). |
| **Recon / Security Drone** | `0.60 m` charcoal quad-rotor (Wraith/Vanguard) / white-yellow 6-rotor ducted hex (`enemy_security_drone_v2`) | Scuffed charcoal or faded white-yellow industrial polymer | Single red/red-amber spotlight lens (`×3.0` one-shot kill). |
| **Boss 1 — Ravager-04** | `7 m` tall hunched bipedal logging mech | Rust-brown steel (`#7B4433`), chipped hazard yellow (`#BA9846`), `"04"` stencil, circular saw arm + glowing orange 3-rod plasma cutter, venting shoulder stacks | **4 bright yellow coolant valves** (2 on shoulder stacks, 2 upper back) that vent bright steam/sparks; front armour reads thick/immune. |
| **Boss 2 — Mire-Siren** | `6 m` hunched bipedal amphibian | Slick dark-green mucus hide (`#2B3F33`), long clawed arms, wide fanged maw | Clusters of pulsing **yellow-green glowing sacs** (`#C8DE56`) across throat and shoulders; flares illuminate wet hide through mist. |
| **Boss 3 — Cryo-Goliath** | `14 m` four-legged Borealis drilling mech | Rust-orange steel (`#964F31`) encrusted in thick shatterable blue-white ice (`#7CA3B8`), conical drill arm + 3-finger claw, amber top beacons | **Large round cyan exhaust core** (`#3CE6F2`) on upper body venting cold vapour, exposed once C4/explosives crack ice plates. |
| **Boss 5 — The Architect Node** | Phase 1: building-sized suspended irregular mass hung from 3 ceiling pillars; Phase 2: `4 m` hovering faceted humanoid | Braided carbon-black lattice (`#202429`) + cracked dull-gold plates (`#9E8248`), faceless faceted head | Intense pulsing cyan chest/shaft core (`#3CE6F2`), sweeping plasma beams, 30 s gravity-pulse telegraph rings. |

### 10.3 Weapons, Vehicles, Environments & Props
- **VX-4 Tactical Carbine (Master Hero Prop):** 11.5" M4 pattern (`680–760 mm`), faded matte black/dark grey parkerized metal (`#2F3236`), 6-position collapsible stock, short 4-sided quad rail, fixed triangular front sight post, boxy EOTech-style holographic sight + folding rear sight, ribbed vertical foregrip, 30-round curved **ribbed polymer** black mag, slotted flash hider or heat-stained plain cylindrical Titanium suppressor (`157 × 38 mm`), Lumen-X light on **3 o'clock** right rail, laser box on **12 o'clock** top rail, **no sling**. Left magwell bears worn `"VX-4 5.56 NATO"` + tiny pale-grey 2-chevron shield.
- **Full Launch Arsenal:** Ashwood Recurve Bow (`1.45 m`, clear recurve tips), Kestrel-9 pistol (`187 mm`), V-9 SMG (side-folding skeleton stock), M870 Timber pump shotgun (worn wood + perforated heat shield), Ranger .308 bolt-action (wood stock + hunting scope), Valkyrie .308 DMR (`1,010–1,100 mm`, AR-10 black chassis, 20-round box mag, long suppressor, bipod), Aegis-01 Railgun (`1,250 mm`, olive thumbhole stock, heat-blued parallel steel rails, copper capacitor wiring, cyan-windowed Quantum Cell), Ending-3 Lattice Carbine (braided carbon-black + dull gold + split cyan emitter, no rails/mag).
- **Armoured 4x4 Rover (`5.2 × 2.2 × 2.3 m`):** Enclosed 4-door matte-green body (`#434E3C`) + dark grey panel armour, bull bar + winch + 4 round lamps, snorkel, grilled windows, roof rack with green cases/jerrycans/orange recovery boards/spare tyre (plain rear door with **no rear-mounted spare**), mud-splattered lower panels; Act IV upgrade bolts a `.50 BMG` post-mounted roof gun with split steel shield (`vehicle_rover_roof_gun_v3`).
- **Key Props:** `ECHO-7 Core` (`14 × 3 cm` dark metal disc, pulsing cyan concentric rings, slots into top recess of `80 cm` grey steel `Base Repair Core` with amber status lights); `Lore Node Drive` (`18 × 11 × 2.5 cm` mud-caked steel drive, 1 amber LED); `Quantum Cell` (`25 cm` brushed steel canister, cyan windows); `Drop-Pod 09` (`3.5 m` tall blunt cone, dark composite + olive stripe + orange strobes + scorched stub base, no legs).

---

## 11. Cinematography & Camera Direction

- **First-Person Gameplay Camera:** Default **90° horizontal FOV** (player setting `70°–110°`), standing eye height `1.68 m` (male) / `1.56 m` (female) (`10 cm` below head top). Motion blur defaults **Off**; headbob/visor sway defaults `60%` (slider `0–100%`). Wall avoidance pulls barrels back smoothly without clipping viewmodels.
- **Two-Layer Tactile Inspection (`bible/14` s7.2):**
  1. *Quick Field Inspect (`I` / Hold `R` mag check):* `3.5 s` deliberate tilt revealing receiver scratches, mud flecks, suppressor heat stain, witness-hole brass, watch battery LED, or lore-drive serials; instantly cancelled by Fire or ADS.
  2. *Free-Orbit Inspection (`Tab + I` or Gunsmith Table):* 360° orbit (`0.008 rad/px`), scroll zoom, **`0.02 m` near clip**, physical thin-lens bokeh DoF (`CinemaPostConfig`: `f/2.8`, `50 mm`), live scene lighting — demands `2048 px/m` texel density and clean normal bevels on every hero weapon and tool.
- **Landmark & Horizon Framing:** Every biome sightline anchors player navigation without a mini-map: the **300 m Anchor Spire (`D1`)** rises on the northern horizon from every high ridge, the **36° Solstice Ring** arcs across the southern sky, the **Hydro-Dam (`C4`)** red beacons anchor the Basin, and 30 m humming power pylons guide traversal along the 22 km Ring Road.
- **Trailer & Marketing Capture Rules (`bible/07`):** Lock hero stills against `bible/05` and `bible/06` before animating; review at full frame rate; never rely on video models for rifle lasers or complex hand reloads; keep everything wet, muddy, frosted, or worn; use `native_capture_png` (never stub `capture_frame`).

---

## 12. Accessibility & Colour-Blind Checks

Verified mathematically in [tools/validate_art_bible.py](tools/validate_art_bible.py) against **WCAG 2.1** and **Machado (2009)** full dichromacy matrices:

### 12.1 Non-Colour Redundancy Law (WCAG 1.4.1)
**No gameplay state relies on hue alone.** Every squad/context ping binds a unique geometric shape that never changes across colour-blind modes:
- *Here:* Ring · *Item:* Square · *Loot:* Lidded Square · *Enemy:* Downward Chevron · *Station:* Hexagon · *Lore:* Dotted Rectangle · *Vehicle:* Barred Diamond · *Danger:* Pointed Triangle.
- *Quest markers:* Main = Solid Diamond · Side = Hollow Diamond · Contract = Dotted Sand Diamond · Squad Rally = Flag.
- *Weather lethality:* Acid Squall adds audible hiss, bubbling puddles, visor droplets/haze, and an optional on-screen acid icon/chime (`bible/14` s9) — never just a sky tint change.

### 12.2 WCAG 2.1 Contrast Audit & Remediation
- Primary HUD `#E6EAEC` on `#0E1318` backdrop = **15.27:1** (WCAG AAA `>= 7.0`).
- Secondary HUD `#8F9AA0` on `#0E1318` = **6.57:1** (WCAG AA `>= 4.5`).
- Warning Amber `#E3B15A` on `#0E1318` = **10.02:1** (WCAG AAA `>= 7.0`).
- **Audit Finding & Fix:** Draft `bible/14` critical red `#D9453B` achieves **4.66:1** on `#000000` and **4.32:1** on `#0E1318` (passes WCAG AA `3.0:1` for large `34 px` ammo numerals, health bars, and triangle ping icons, but falls just under `4.5:1` for small normal-size text). Therefore, `#D9453B` (`ui_crit_red`) is retained for large numerals/icons and black-backed alerts, while small `<18 pt` critical labels on `#0E1318` plates (watch `<34°C` readout, recipe shortfall text) use calibrated **`#E6574C`** (`ui_crit_red_text`, **5.26:1** WCAG AA).
- **Worst-Case Composited Subtitles:** `#E6EAEC` over `#000000` at 60% opacity achieves **5.71:1** over sunlit Caldera snow (`#D6DEE6`) and **5.30:1** over Glass Wastes Heat Dome sky (`#EDE4CC`) — passing WCAG AA `>= 4.5:1` across every biome.
- **High-Contrast Mode:** `#FFFFFF` text on `#000000` opaque plates (**21.0:1**), warning `#FFE066` (**16.2:1**), critical `#FF6B5E` (**7.67:1**).

### 12.3 Machado (2009) Dichromacy-Verified UI Remaps

All three dedicated colour-blind modes thicken ping/HUD outlines (`2 px`), preserve shapes, and guarantee both **simulated WCAG AA contrast (`>= 4.5:1`)** and **minimum pairwise CIE76 ΔE `>= 16.0`** across all 6 slots (Danger, Warning, Players 1–4):

| Mode | Danger | Warning | P1 | P2 | P3 | P4 | Min Sim Contrast | Min Pairwise Sim ΔE |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **Protanopia** | `#F59E2D` | `#F2E279` | `#7DC4F5` | `#F5E6B8` | `#5B8CE0` | `#CBD8E6` | **6.09:1** | **21.7** |
| **Deuteranopia** | `#F28B30` | `#F0DF7A` | `#70BDF2` | `#F4E5B5` | `#6E91E8` | `#D6E2EE` | **5.83:1** | **18.4** |
| **Tritanopia** | `#F04A4A` | `#F5A3B5` | `#6FD8CF` | `#F28D7D` | `#E6F0F2` | `#46A6AA` | **4.83:1** | **16.1** |

### 12.4 Visual Comfort & Photosensitivity Guardrails
- **Lightning & Muzzle Flash Limiter:** Optional photosensitive mode caps lightning flash frequency (`<= 2 Hz`) and peak screen-fill bloom luminance (`<= 0.35` SDR equivalent) without hiding gameplay cues.
- **Visor & Motion Sliders:** Independent `0–100%` sliders for rain/frost visor opacity (`100%` default), headbob/visor sway (`60%` default), and screen shake (`100%` default).
- **First-Launch Brightness Calibration:** Dedicated night-field silhouette screen at first boot to verify the readable-night floor on the player's monitor.
- **Thermal & Reticle Customization:** Selectable white-hot / black-hot thermal palettes and colour/shape-configurable reticles, plus optional directional sound radar ring (`10%` screen radius) and non-speech sound captions (`[Branch snap, left]`, `[Storm]`).

---

## 13. Master Do / Don't Checklists

| Discipline | DO (Shippable Standard) | DON'T (Automatic Review Rejection) |
| --- | --- | --- |
| **Colour & Materials** | Keep all world albedos inside `[30, 240]` sRGB (`AE-VAL-0301`/`0302`), delighted (`\|r\| < 0.85`), binary metal (`0`/`1 ± 0.1`), and non-flat roughness. Use calibrated `#232528` for Wraith and `#1E2623` for Black Glass Dunes. | Don't bake AO or top-down sky gradients into albedos. Don't use cyan, purple, gold, or acid green on player UI or human gear. Don't paint metallic grey values (`0.3–0.7`) on rusted steel. |
| **Lighting & Post** | Grade upstream of Troy Sobotka AgX in `CinemaPostConfig`; hold the `>= 4%` readable-night floor; keep active sector local lights `<= 32` by default; match fog `visibility_m` to weather front rules. | Don't crush nights to pure black. Don't bake a second colour grade into albedo textures. Don't tint plain Torrential Downpours green. Don't call Aether's rendering path Lumen or Nanite. |
| **Characters & Factions** | Keep Wraith (`#232528`) clearly darker than Vanguard (`#3B3F43`); draw dark glass lenses on all quad-tube NVGs; put Rook's burn scar on his **left**; keep two chevrons pointing **up** on Vanguard/Wraith shields. | Don't add glowing NVG lenses, readable gibberish patches/road signs, red crosses on Doc, lit chest tablets on Tinker, weapon camos, or a character model for Marcus Vance. |
| **Weapons & Vehicles** | Build VX-4 from `turn41_1` (short quad rail, fixed front post, EOTech hood, vertical grip, curved ribbed polymer mag, 3-o'clock light, 12-o'clock laser, no sling). Build Rover from `turn36_2` (no rear-door spare) + roof gun `v3`. | Don't emit lasers from optics/receivers/hands or draw visible beams in dry clear air. Don't copy the stockless `turn41_1` error, wood-stock AK, or pickup-body Rover errors. |
| **Environments & Props** | Snap base building pieces to `3.0 m × 2.4 m`, Y-up, metres, base-center pivot; include UV2 (`>= 0.85`) on `hero` and `environment`; keep foliage under `8,000` tris with `>= 3` LOD levels; draw the Solstice Ring as a thin silver arc (`ring_at_night_v2`). | Don't inflate props to `hero` class. Don't export `.uasset`/`.unitypackage` (`AE-IMP-0001`). Don't draw a giant Saturn-like ring in-game or place boats for the player in Sunken Basin. |
| **UI & Accessibility** | Keep all HUD inside the `4%` visor safe margin; pair every colour with a unique shape; use `#E6574C` for small critical labels on `#0E1318`; test every screen in Protanopia, Deuteranopia, Tritanopia, and 140% localized string length. | Don't add a mini-map, hunger/thirst bar, numeric HP counter, or HUD storm countdown timer. Don't ship any text pair below WCAG AA `4.5:1` (`3.0:1` large/icons). |
