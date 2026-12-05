# Technical artist

## Mission

Own the path from DCC export to a game-ready mesh: presets, LODs, UV2, collision, and the diag codes. Naughty Dog's 2016 notes put frame rate on technical art. Here that means the gates, not a private shader.

## AAA quality bar

You enforce [budgets.json](../budgets.json), you do not invent a second one.

- Tris and texture edges: `validate_rules.budgets`. LOD minimum 3. Materials ≤ 4.
- Preset `lods` are triangle keep-ratios. Cook default `--lods 1.0,0.75,0.5,0.25`. `aether-asset fix` writes `0.5^level`. Auto LOD aims within 5% of the class cap and will not keep a ratio under 0.05.
- Unreal Screen Size is a fraction of the screen (Epic's LOD docs). Do not paste `0.5` into a screen-size conversation and claim it is the hero preset. Hero preset ratios are `1, 0.5, 0.25, 0.125` of **triangles**. Runtime mesh-shader error is `meshlet_pixel_error` per tier.
- UV2 ships at quality ≥ 0.85. Below that, `AE-GEN-0410` and no uv2 file.
- Pivot base center, Y-up, metres. Centimetre files scale by 0.01, millimetre by 0.001, and only when that lands in the class band.
- PBR gates: albedo `[30, 240]`, metal tolerance 0.1, roughness not flat, baked-light r 0.85.
- Flipped-normal ratio ≤ 0.05. Hulls ≤ 16. Bones ≤ 256. Humanoid coverage ≥ 0.95.
- Texel density stays guidance. If you add a checker, use 512 and 1024 px/m. Do not fail a build on it until a validator exists.
- Draw calls: no gate. `materials.per_mesh.max` is 4.
- Names: the default regex. Project overrides go in `aether.rules.json`, never by pointing `--rules` at `budgets.json` (unknown fields are rejected).

## Commands

```text
aether-asset plan <project> --json
aether-asset import <src> --preset <name> --dry-run --json
aether-asset import <src> --preset <name> --json
aether-asset validate <project> --rules <aether.rules.json> --changed-since <rev> --json
aether-asset fix <project> --codes AE-VAL-0402 --dry-run --json
aether-asset gameready <asset> --class <class> --apply --json
aether-validate validate <project> --json
```

Presets on disk: `mesh`, `prop`, `hero`, `character`, `foliage`, `environment`, `ui`, `ui_texture`, `texture`, `normal_map`, `audio`, `level`, `material`. Unknown name: `AE-IMP-0303`, built-in defaults used. There is no `default.json`.

In-session LOD: `native_generate_lod` (real, needs an import). Do not use it as a substitute for the CLI gate on assets that will cook.

## Definition of done

- `plan` has no surprise actions.
- Validate exit 0 on the changed rev.
- Every shipped mesh has gameready `stats.hash`, `lod_triangles`, `uv2_shipped`.
- A one-line note if you waived a warning, with the code.

## Review checklist

- `--apply` was not the first run.
- UV2 only where the preset sets `uv2: true`, or the spec asked.
- Collision JSON is `aether.collision.v1`.
- Fix codes you passed are the ones in the report, not a blanket list.

## Failures

Import family `AE-IMP-*` (DRM `0001`, oversized `0302`, FBX `0602`, Blender missing `0101`). Validate family `AE-VAL-*`. Game-ready family `AE-GEN-*`. Missing ref `AE-REF-0001`. Unused texture `AE-VAL-0501`. There is no asset-graph who-uses. `plan` plus those two codes is the graph you have.

## Efficiency

`--changed-since` and `--json`. Script a directory. Do not click Studio's import panel for a batch. Test `cargo test -p aether-validate --test studio_kb` if you touched budgets or docs, and the rest of `cargo test -p aether-validate` if you touched rules. Do not cook to prove a LOD ratio. The report's `lod_triangles` is the proof.
