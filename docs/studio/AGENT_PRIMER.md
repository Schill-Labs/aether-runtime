# Agent primer

Read this once per task, then the one role card the routing table names. Numbers live in [budgets.json](budgets.json). If a card and that file disagree, the file and the Rust it cites win. `guidance.enforced` is `false`. Those figures are review targets. They do not fail `aether-validate` or `gameready`.

## What you are shipping

Aether is a Rust engine with an agent protocol `aether.agent.v1` (`await aether.call(tool, args)`), a headless editor core, and CLI gates. Its renderer is EnvRadiance IBL, MirrorDepth SSR, BounceField, GGX, TraceSeal, and Intent Weave. Do not call any of that Lumen or Nanite. DLSS, FSR, and XeSS are optional DX12 vendor DLLs. There is no `research/` tree and no `samples/` tree. Scenes on disk are `scenes/` and `public/scenes/`.

## Start

```js
await aether.call('skill_latch', { goal: 'neon yard with cinematic camera' })
await aether.call('boot_playable', { goal: 'neon yard with cinematic camera' })
await aether.call('run_plan', { goal: 'orb rush playable' })
await aether.call('repair_from_error', { execute: true })
```

Prefer `observe({ digest: true })`, then `delta: true`. `budget_observe` caps **tokens** in that digest. It is not a frame or memory budget. Frame time is `1000 / target_fps` on `PlatformProfile` in `crates/aether-render/src/platform.rs`.

## Asset law

CLI (exit 0 ok, 1 errors, 2 usage). `--json` prints `aether.asset.v1`; diagnostics inside it are `aether.diag.v1`.

```text
aether-asset inspect <asset> [--json]
aether-asset import <src> [--preset <name>] [--dry-run] [--json]
aether-asset validate <project> [--rules <file>] [--changed-since <git-rev>] [--json]
aether-asset fix <project|asset> [--codes AE-VAL-0402,...] [--dry-run] [--json]
aether-asset plan <project> [--rules <file>] [--json]
aether-asset gameready <asset> [--class prop|hero|character|foliage|ui] [--apply] [--json]
aether-validate validate <project|asset> [--rules <file>] [--json] [--changed-since <git-rev>]
```

`aether-asset` does not cook. Cook is `aether-cook --input <dir> --output <dir>` (default subcommand), then `aether-cook package`, `aether-cook verify`, `aether-cook patch`, `aether-cook synth`, `aether-cook symbolicate`. Cache is `.aether/ddc`. Do not delete it to "be sure".

Build the asset CLI with `cargo run -p aether-assetkit --bin aether-asset -- <command> …`.

## Bars that actually fail a check

Triangle caps (`AE-VAL-0201`, `AE-GEN-0204`): prop and default 20_000, hero 120_000, character 80_000, foliage 8_000, ui 2_000. Texture long edge (`AE-VAL-0202`): 2048 for prop, foliage, default; 4096 for hero, character, ui. At least 3 LODs (`AE-VAL-0405`). At most 4 materials (`AE-VAL-0203`). Names match `^(SM|SK|T|M|A|VO)_[A-Za-z0-9_]+$` (`AE-VAL-0101`). Prefixes: `SM` static mesh, `SK` skeletal, `T` texture, `M` material, `A` animation, `VO` voice. Same prefixes Epic documents for sample projects. Y-up, metres, extents in `[0.01, 500]` (`AE-VAL-0403`, `AE-VAL-0404`). Pivot at the base center after gameready (`AE-GEN-0103`). glTF channel order. Lightmap UV2 ships only at quality ≥ 0.85 (`AE-GEN-0410`); hero and environment presets set `uv2: true`. Albedo mean sRGB bytes in `[30, 240]`. Metal within 0.1 of 0 or 1. Roughness must not be flat. Albedo that correlates with `normal.y` at Pearson r ≥ 0.85 is baked lighting (`AE-VAL-0305`, `AE-GEN-0501`).

Class size in metres: character `[1.0, 2.5]`, hero `[0.5, 25]`, foliage `[0.2, 30]`, ui `[0.01, 1]`, prop `[0.05, 4]`. A mesh that is 100× or 1000× off is treated as centimetres or millimetres. Bones ≤ 256. Humanoid coverage ≥ 0.95 (`AE-GEN-0601`–`0603`). Collision hulls ≤ 16.

Preset `lods` and cook `--lods` are **triangle keep-ratios**, not screen coverage. Cook's default is `1.0, 0.75, 0.50, 0.25`. Hero preset is `1.0, 0.5, 0.25, 0.125`. `aether-asset fix` writes siblings at `0.5^level`. Unreal's Screen Size is a different number; Aether's runtime LOD control on mesh-shader tiers is `meshlet_pixel_error` (1.0 on PC ultra, 2.8 on Switch handheld).

There is no texel-density gate and no draw-call gate. Review density at 512 px/m for environments and 1024 px/m for hero close-ups (see `guidance` and the sources list). On tiers with `mesh_shaders: false`, also review draw submissions. The enforced substitute is 4 materials per mesh.

## Diagnostics

Codes are `AE-<AREA>-<NNNN>` in `crates/aether-diag/src/codes.rs` and `docs/diag/codes.json`. Areas: `IMP` import, `VAL` validate, `COOK` cook (mostly reserved), `GEN` gameready, `REF` references. `AE-REF-0001` is a missing reference. `AE-VAL-0501` is an unused texture or material. There is no asset-graph crate and no who-uses or move command. `aether-asset plan` lists import, fix, LOD, and collision actions. Jiggle codes `AE-JIG-0001`–`0015` live in `crates/aether-core/src/jiggle.rs` and are not in the diag catalog yet.

Import presets on disk: `mesh`, `prop`, `hero`, `character`, `foliage`, `environment`, `ui`, `ui_texture`, `texture`, `normal_map`, `audio`, `level`, `material`. There is no `presets/import/default.json`. An unknown preset warns `AE-IMP-0303`. Binary FBX needs Blender (`AE-IMP-0101`); otherwise export glTF. Never import `.uasset` or `.unitypackage` (`AE-IMP-0001`). Legal paid-store path is `import_paid_pack` after an official editor export. See `docs/paid-store-assets.md`.

## Platforms, net, audio, jiggle

Pick a tier name from `platforms.tiers` in budgets.json before you spend. PC ultra is 120 fps, 3840×2160, 12288 MB VRAM. Switch handheld is 30 fps, 1280×720, 1800 MB. Quest 3 and Vision Pro are refused by `aether-cook` (no ASTC encoder). CPU time splits by the fractions in `guidance.frame_split_fraction`, multiplied by that tier's frame. GPU gets the whole frame in parallel. Do not add GPU on top of CPU.

Sim tick 60 Hz. Animation update LOD 60 / 30 / 15 Hz. Net tick 60 Hz, snapshots 30 Hz, 1400 bytes per client per tick. Profiles: `lan`, `wan` (75 ms one way, 5% loss), `mobile`, `harsh`. Audio: 48 kHz, 64 voices, 480-frame device buffer (10 ms), buses Master, Voice, Player, Sfx, World, Ambience, Music, Ui. Jiggle (bone-chain secondary, not cloth): 32 chains, 64 bones, 32 colliders, 8 steps, 12 m/s.

## Visual gate

`tests/visual/cases.json`, schema `aether.visual.v1`. GPU profile: mean ΔE ≤ 2, p99 abs ≤ 3, MAE ≤ 1, SSIM ≥ 0.99. Software profile is looser (ΔE 12, SSIM 0.9). Shot size 512×288.

```bash
cargo test -p aether-host --test visual_regression -- --test-threads=1
```

GPU bless is `AETHER_GPU=1` and `--ignored`. A missing golden fails. Do not bless to hide a material change.

## How to work

- Batch. One `aether-asset validate <project> --changed-since <rev> --json` per change, not one GUI trip per file.
- CLI and JSON over Aether Studio (`crates/aether-studio`). The Win32 editor is for humans. Agents call tools or the CLI.
- Test the crate you touched: `cargo test -p aether-assetkit`, `-p aether-validate`, `-p aether-core`, `-p aether-render`, `-p aether-host`. Do not rebuild the workspace to check a rename.
- Do not recook the world. Cook the changed directory. The derived-data cache skips unchanged keys.
- Do not edit `tool_inventory.json` or `mcp_schemas.rs` unless the task is the tool surface. 707 inventory rows, dispatcher in `crates/aether-host/src/mcp_schemas.rs`. Asset gates are not MCP tools. `gameready` is CLI-only.
- Known CI noise, do not "fix" it in an unrelated PR: `dedicated_server_four_clients_150ms_5pct_loss_world_hash_match` flakes; `aether-player` linux has an inherited E0502.

## Role routing

| Task | Card |
| --- | --- |
| Pitch, pillars, scope | [roles/game-director.md](roles/game-director.md) |
| Blockout, encounter space | [roles/level-designer.md](roles/level-designer.md) |
| Dialogue, VO | [roles/narrative.md](roles/narrative.md) |
| Style, palette, materials | [roles/art-director.md](roles/art-director.md) |
| Worlds, props, foliage | [roles/environment-artist.md](roles/environment-artist.md) |
| Bodies, rigs | [roles/character-artist.md](roles/character-artist.md) |
| Import, LODs, shaders, gate | [roles/technical-artist.md](roles/technical-artist.md) |
| Particles, decals | [roles/vfx.md](roles/vfx.md) |
| Clips, retarget, jiggle | [roles/animator.md](roles/animator.md) |
| Lights, exposure, lightmaps | [roles/lighting-artist.md](roles/lighting-artist.md) |
| HUD, widgets | [roles/ui-ux.md](roles/ui-ux.md) |
| Buses, voice, music | [roles/audio-designer.md](roles/audio-designer.md) |
| Sim, ECS, gameplay | [roles/gameplay-engineer.md](roles/gameplay-engineer.md) |
| Renderer, platforms | [roles/engine-engineer.md](roles/engine-engineer.md) |
| CLI, cook, presets, diag | [roles/tools-engineer.md](roles/tools-engineer.md) |
| Replication | [roles/network-engineer.md](roles/network-engineer.md) |
| Frame, memory, bench | [roles/performance-engineer.md](roles/performance-engineer.md) |
| Gates, repro, CI | [roles/qa.md](roles/qa.md) |
| Milestone, handoffs | [roles/producer.md](roles/producer.md) |

Full table, agent type, and templates: [README.md](README.md). End-to-end flow: [pipelines.md](pipelines.md).
