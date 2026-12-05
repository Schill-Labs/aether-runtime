# Studio knowledge base

This folder is how an agent behaves like a senior on Aether. It is grounded in this repo's crates and CLIs. Industry numbers are marked guidance in [budgets.json](budgets.json) and are not gates.

Every agent reads [AGENT_PRIMER.md](AGENT_PRIMER.md) first (one page), then one role card, then [pipelines.md](pipelines.md) if the task crosses a handoff.

## How to use it

1. Name the task in the table below. Open that card. Do not read all 19.
2. Pull numbers from [budgets.json](budgets.json). `validate_rules` matches `Rules::standard()` in `crates/aether-validate/src/rules.rs`. `guidance.enforced` is false.
3. Run the card's commands. Prefer `--json` and `aether.call`. Aether Studio (`crates/aether-studio`) is the human GUI.
4. Stop at the card's definition of done. A green `aether-asset validate` on untouched files is not done.
5. File bugs with [templates/bug-report.md](templates/bug-report.md). Include the `AE-*` code and the command.

Agent type is who should hold the pencil, not a permission check. Any agent may do the work. The preferred one is the cheapest that stays senior at that step.

| Task | Role card | First command | Preferred agent |
| --- | --- | --- | --- |
| Pitch, pillars, what is in the milestone | [roles/game-director.md](roles/game-director.md) | [templates/one-page-pitch.md](templates/one-page-pitch.md) | Claude |
| Blockout, encounter, metres | [roles/level-designer.md](roles/level-designer.md) | [templates/level-brief.md](templates/level-brief.md) | Cursor |
| Dialogue, barks, VO files | [roles/narrative.md](roles/narrative.md) | `aether-asset import` with preset `audio` | Claude |
| Style pillars, palette, material rules | [roles/art-director.md](roles/art-director.md) | [templates/art-bible.md](templates/art-bible.md) | Antigravity / Gemini |
| Props, kits, foliage, sets | [roles/environment-artist.md](roles/environment-artist.md) | `aether-asset import` with preset `environment` or `prop` | Cursor |
| Characters, rigs, skin weights | [roles/character-artist.md](roles/character-artist.md) | `aether-asset gameready` `--class character` | Cursor |
| LODs, presets, UV2, the gate | [roles/technical-artist.md](roles/technical-artist.md) | `aether-asset plan` | Grok |
| Particles, decals, overdraw | [roles/vfx.md](roles/vfx.md) | `aether-asset validate` | Antigravity / Gemini |
| Clips, retarget, secondary motion | [roles/animator.md](roles/animator.md) | `aether.call('play_anim', …)` | Cursor |
| Lights, exposure, no baked albedo | [roles/lighting-artist.md](roles/lighting-artist.md) | `aether-asset gameready` | Antigravity / Gemini |
| HUD and widgets | [roles/ui-ux.md](roles/ui-ux.md) | `aether-asset import` with preset `ui` | Cursor |
| Buses, voice, music | [roles/audio-designer.md](roles/audio-designer.md) | `aether-asset import` with preset `audio` | Grok |
| Gameplay sim, ECS skills | [roles/gameplay-engineer.md](roles/gameplay-engineer.md) | `aether.call('ecs_compose', …)` | Codex |
| Renderer, tiers, TraceSeal, weave | [roles/engine-engineer.md](roles/engine-engineer.md) | `cargo test -p aether-render` | Codex |
| CLI, cook, diag, presets | [roles/tools-engineer.md](roles/tools-engineer.md) | `aether-asset validate` `--json` | Codex |
| Replication, lag, dedicated server | [roles/network-engineer.md](roles/network-engineer.md) | `cargo test -p aether-core --test net_integration` | Codex |
| Frame, VRAM, benches | [roles/performance-engineer.md](roles/performance-engineer.md) | `aether-bench pipeline-subsystems` | Grok |
| Gates, goldens, repro | [roles/qa.md](roles/qa.md) | `aether-asset validate` `--changed-since` | Grok |
| Schedule, handoffs, scope | [roles/producer.md](roles/producer.md) | [pipelines.md](pipelines.md) | Claude |

## Templates

| Doc | File |
| --- | --- |
| Game design document | [templates/gdd.md](templates/gdd.md) |
| One-page pitch | [templates/one-page-pitch.md](templates/one-page-pitch.md) |
| Level brief | [templates/level-brief.md](templates/level-brief.md), schema [templates/level-brief.schema.json](templates/level-brief.schema.json) |
| Art bible | [templates/art-bible.md](templates/art-bible.md) |
| Asset request | [templates/asset-spec.md](templates/asset-spec.md) |
| Technical design | [templates/tdd.md](templates/tdd.md) |
| Bug report | [templates/bug-report.md](templates/bug-report.md) |

## What is real, and what is not

Real asset commands are the six on `aether-asset` plus `aether-validate validate`, `aether-cook` (and `package`, `patch`, `verify`, `synth`, `symbolicate`), and `aether-bench` (`preflight`, `audit-retained`, `compare`, `fg-quality`, `pipeline-subsystems`, `subsystems`, `phase4`). The argv parsers are hand-written. There is no clap command enum.

Not in this repo: an asset-graph crate, a who-uses command, a move command, a texel-density validator, a draw-call validator, `presets/import/default.json`, a `research/` directory, a `samples/` directory. References are `AE-REF-0001` and `AE-VAL-0501`. `aether-asset plan` is the action list.

`budget_observe` is a token cap on `observe`. Frame and memory budgets are the platform profiles.

## Sources

Enforced numbers cite the `sources` map in [budgets.json](budgets.json). Guidance cites published practice, not a second Aether config:

- Epic, [Creating and Using LODs](https://dev.epicgames.com/documentation/unreal-engine/creating-and-using-lods-in-unreal-engine). Screen Size is a fraction of the screen. Auto Compute splits that fraction by LOD count, and Epic's own walkthrough then overrides it. Aether stores triangle keep-ratios instead.
- Epic, [Recommended Asset Naming Conventions](https://dev.epicgames.com/documentation/en-us/unreal-engine/recommended-asset-naming-conventions-in-unreal-engine-projects). `SM_`, `SK_`, `T_`, `M_` match the pattern in `Rules::standard`.
- Vít Chalany, [Texel density](https://vitchalany.com/reference/texel-density/). 256 / 512 / 1024 / 2048 px/m by camera distance. Aether does not enforce this.
- Naughty Dog, [GDC 2012 outsourcing notes](https://www.naughtydog.com/blog/naughty_dog_at_gdc_2012). Style bibles and spec sheets are how they kept an outsource loop honest. The templates here are that idea, pointed at Aether commands.
- Naughty Dog via 80 Level, [The Last of Us Part II](https://80.lv/articles/how-naughty-dog-created-the-immersive-world-of-the-last-of-us-part-ii). Weapons kept under 25,000 triangles, which sits between Aether's prop cap (20,000) and character cap (80,000). Physics body count, not poly count, was their quantity cap.
- Naughty Dog, [Technical Art, SIGGRAPH 2016 course](https://advances.realtimerendering.com/other/2016/naughty_dog/NaughtyDog_TechArt_Final.pdf). PBR, few parameters, and the tech artist owns frame rate. VFX quads shrink to the flipbook frame so overdraw stays in budget.
- Guerrilla, [Art Process](https://gdcvault.com/play/1015848/Guerrilla-s-Art-Process-Past) and [Asset Production](https://gdcvault.com/play/1023158/Art-Direction-Bootcamp-Guerrilla-Games). Art direction and game direction share the world; outsource quality depends on the brief, not on a final-hour note.
- Yuriy O'Donnell, [FrameGraph, Frostbite, GDC 2017](https://www.gdcvault.com/play/1024612/FrameGraph-Extensible-Rendering-Architecture-in). A frame is a graph of passes with transient targets. Aether's answer is Intent Weave plus the platform profile, not a copy of FrameGraph.
- Tiago Sousa on [id Tech 6](https://www.dsogaming.com/interviews/id-software-tech-interview-dx12-vulkan-mega-textures-pbr-global-illumination-more/). The bar they state is looking right and holding above 60 Hz on every platform they ship. Aether's Switch docked and handheld profiles are 30 fps on purpose. Do not pretend those tiers are 16.6 ms.
- Unity, [Draw call batching](https://docs.unity3d.com/Manual/DrawCallBatching.html). Draw calls are a CPU submit cost. Aether does not gate them. Mesh-shader tiers spend `meshlet_pixel_error` and the triangle caps.

Pipeline detail that this folder does not repeat: `docs/pipeline/CLI.md`, `docs/pipeline/VALIDATION.md`, `docs/pipeline/GAMEREADY.md`, `docs/pipeline/VISUAL_GATE.md`, `docs/diag/README.md`.
