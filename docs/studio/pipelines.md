# Pipelines

One path from a sentence to a shippable pak. Each step names the artifact it must leave and who picks it up. Commands are the real CLIs. Agent preference is from the [routing table](README.md).

Do not recook or revalidate the world at every hop. `aether-asset validate --changed-since <rev>` and `aether-cook` with the derived-data cache (`.aether/ddc`) are the whole efficiency story.

## 1. Pitch to pillars

**Who:** game director, preferred agent Claude. Producer opens the milestone.

**In:** a goal sentence. **Out:** [templates/one-page-pitch.md](templates/one-page-pitch.md) plus the pillar list in [templates/gdd.md](templates/gdd.md). The pitch names one `platforms.tiers` key from [budgets.json](budgets.json). That key fixes fps, resolution, VRAM, `meshlet_pixel_error`, and `max_dynamic_lights`.

**Handoff:** art director and level designer get the pitch. Nobody models until the tier is chosen. A Switch handheld pitch (30 fps, 1800 MB, texture edge 1024) is a different game from PC ultra (120 fps, 12288 MB, edge 4096).

## 2. Art bible and asset requests

**Who:** art director, preferred agent Antigravity / Gemini for references and stills. Claude writes the bible if the input is text.

**In:** pillars. **Out:** [templates/art-bible.md](templates/art-bible.md). Palette and materials must be legal under the PBR gates: albedo mean in `[30, 240]`, metal near 0 or 1, roughness not flat, no baked lighting in albedo.

**Handoff:** environment, character, VFX, and UI get one [templates/asset-spec.md](templates/asset-spec.md) per asset. Guerrilla's outsource loop works because the brief is the contract (GDC, Van Der Gaag). A spec without a class (`prop`, `hero`, `character`, `foliage`, `ui`) is not a spec. The class selects the triangle cap.

## 3. Level brief and blockout

**Who:** level designer, preferred agent Cursor. Gameplay engineer greys the space in if the brief needs a win condition.

**In:** pitch, art bible. **Out:** `level-brief.json` valid against [templates/level-brief.schema.json](templates/level-brief.schema.json), plus a blockout mesh or map.

**Commands:**

```text
aether-asset import <blockout> --preset level --json
aether-asset validate <project> --json
```

Y-up, metres, extents inside `[0.01, 500]`. `AE-VAL-0403` and `AE-VAL-0404` mean the blockout is in the wrong unit or the wrong up axis. Fix with `aether-asset fix` or re-export. Do not scale it in the editor by hand and call it done.

**Playable check** (gameplay engineer, preferred agent Codex):

```js
await aether.call('boot_playable', { goal: '<the brief goal>' })
await aether.call('observe', { digest: true })
```

**Handoff:** `world_hash` from observe, and the brief's `class_mix`, go to the artists. Final art replaces blockout meshes. It does not invent a new layout.

## 4. Final art

**Who:** environment artist, character artist, animator, VFX, UI, audio. Preferred agents: Cursor for meshes and UI, Antigravity / Gemini when the review is a picture, Grok for audio batch import.

**In:** asset spec. **Out:** a DCC export that import accepts: glTF, GLB, FBX, OBJ, textures, or audio. Not `.uasset`, not `.unitypackage` (`AE-IMP-0001`).

**Commands, per asset, not per folder of unrelated work:**

```text
aether-asset import <src> --preset <prop|hero|character|foliage|environment|ui|ui_texture|normal_map|audio> --json
aether-asset gameready <asset> --class <class> --json
```

`--apply` only after the JSON report is understood. Apply writes the mesh, `<file>.collision.json` (`aether.collision.v1`), and `<file>.uv2.json` when UV2 quality ≥ 0.85.

Character extras: bones ≤ 256, humanoid coverage ≥ 0.95, capsule collision. Animator adds clips named `A_*` and stays inside jiggle limits (32 chains, 64 bones, 32 colliders). Audio files are `VO_*` or the project pattern, preset `audio`, 48 kHz, and the mix stays inside 64 voices.

**Handoff to technical artist:** the import report, the gameready report (`stats.hash`, `lod_triangles`, `uv2_quality`), and the spec. Missing references are `AE-REF-0001`. There is no who-uses command. `aether-asset plan <project> --json` is the action list.

## 5. Game-ready gate

**Who:** technical artist, preferred agent Grok (batch JSON). Codex if a preset or validator has to change.

**In:** imported assets. **Out:** validate exit 0 on the changed set, gameready exit 0 for every shipped mesh.

```text
aether-asset validate <project> --changed-since <git-rev> --json
aether-asset fix <project> --dry-run --json
aether-asset gameready <asset> --class <class> --apply --json
```

LOD files are `_LOD1`, `_LOD2`, … Triangle keep-ratios come from the preset or from fix at `0.5^level`. Do not confuse those ratios with Unreal Screen Size. Minimum LOD count is 3 (`AE-VAL-0405`).

**Handoff:** the validate JSON and the list of `stats.hash` values go to lighting and QA. Lighting does not start from a mesh that still fails `AE-GEN-0410` or `AE-GEN-0501`.

## 6. Lighting

**Who:** lighting artist, preferred agent Antigravity / Gemini for image review, Cursor for tool calls.

**In:** game-ready meshes, UV2 where the preset asked for it (hero, environment). **Out:** a lit scene whose albedo still passes the baked-light check.

Lights go through `native_set_point_lights` and `native_set_spot_lights` (both real uploads to the renderer), not through a painted albedo. `capture_frame` is a stub. A picture for review is `native_capture_png`. Dynamic light counts must sit under the tier's `max_dynamic_lights` (64 on Switch handheld, 4096 on PC ultra). Exposure and tone map are AgX in `cinema_post`, not a second color grade baked into textures.

**Handoff:** a captured frame to QA. The visual gate compares that frame. Do not bless a golden to approve a lighting change you have not looked at.

## 7. Cook

**Who:** tools or performance engineer, preferred agent Codex for cooker changes, Grok to run the cook.

**In:** game-ready project, tier name. **Out:** `cooked.apak` (APAK v3) plus a cook JSON summary.

```text
aether-cook --input <dir> --output <out> --target <tier> --lods 1.0,0.75,0.5,0.25
aether-cook verify <out>/cooked.apak
```

Default texture edge is 1024 unless `--texture-dim` or the target cap says otherwise. Target caps: 4096 on PC ultra, PS5, Xbox Series X; 2048 on min-spec, Series S, Switch 2; 1024 on Switch docked and handheld. `meta_quest_3` and `apple_vision_pro` error out (no ASTC encoder). `server` strips textures and audio. `--ffmpeg` is off unless you pass it. Unchanged inputs hit `.aether/ddc`. Do not `--force` unless the cooker version changed.

`native_cook_and_package` is the in-session path. `cook_latch` and `cook_seal` are stubs. Ship with the CLI.

## 8. Visual gate

**Who:** QA, preferred agent Grok to run it, Antigravity / Gemini to read a heatmap.

```bash
cargo test -p aether-host --test visual_regression -- --test-threads=1
```

GPU profile (the one that matters on a GPU machine): mean ΔE ≤ 2, p99 abs diff ≤ 3, MAE ≤ 1, SSIM ≥ 0.99, shot 512×288. Software profile is the CPU fallback (ΔE ≤ 12, SSIM ≥ 0.9). Cases live in `tests/visual/cases.json`. `greybox_hero_roughness` must **fail** the hero golden (roughness +0.3). A gate that passes that case is broken.

Bless only with `AETHER_VISUAL_BLESS=1` after a human or a director has accepted the new pixels. Record the command in the bug or the PR.

**Handoff:** `report.json` under the visual evidence dir, to the producer.

## 9. Package and ship

**Who:** tools engineer runs it, producer accepts it, QA smoke-checks the player.

```text
aether-cook package --target <tier> --input <dir> --output <dir> --name <Game> --smoke
aether-cook verify <pak>
```

`package` copies `aether-player`, the pak, a launcher, and `game_manifest.json`. Symbols land beside the build. `aether-bench pipeline-subsystems` is the performance smoke when the change touched render or the cook. `aether-bench fg-quality` is for frame-generation captures, not for every art PR.

Network changes do not ship on a cook alone. Run `cargo test -p aether-core --test net_integration`. The four-client 150 ms / 5% loss test flakes. A single flake is not a ship blocker. A new failure of `dedicated_server_and_client_handshake_roundtrip` is.

## Definition of shipped

- Pitch tier matches the `--target` that was cooked.
- `aether-asset validate` exit 0 for the changed rev.
- Every shipped mesh has a gameready `stats.hash`.
- Visual gate matches its `expect` (`greybox_hero` pass, roughness case fail).
- `aether-cook verify` exit 0.
- No `AE-IMP-0001`, no `AE-GEN-0204`, no `AE-GEN-0410` left in the JSON.

The producer does not accept a folder of screenshots in place of those exit codes.
