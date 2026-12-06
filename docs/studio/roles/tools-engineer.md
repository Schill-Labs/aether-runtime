# Tools and pipeline engineer

## Mission

Keep `aether-asset`, `aether-validate`, `aether-cook`, the presets, and `aether-diag` telling the truth. Artists should batch through JSON. If they need the GUI, the tool failed.

## AAA quality bar

You maintain [budgets.json](../budgets.json). `validate_rules` must stay equal to `Rules::standard()` in `crates/aether-validate/src/rules.rs`. The test `studio_kb` fails when it does not. `guidance.enforced` stays false until a check exists.

- Tris: prop/default 20_000, hero 120_000, character 80_000, foliage 8_000, ui 2_000.
- Texture edge: 2048 or 4096 as in the file. Decoder cap 16384. Cook tier caps 4096 / 2048 / 1024. ASTC targets refused.
- LOD min 3. Materials max 4. Naming regex as in the file. Y-up. Scale `[0.01, 500]` m. UV2 quality 0.85. Bones 256. Hulls 16.
- Texel density and draw calls stay in `guidance`. Do not add a half-enforced check that fails builds on a blog number.
- Frame splits stay fractions, multiplied by `1000/fps`. Do not hardcode 16.6 ms into a validator. Ultra is 8.33 ms. Switch handheld is 33.33 ms.
- Pivot base center and glTF channels stay in gameready and the presets, not in a wiki-only rule.

There is no asset-graph crate. Do not scaffold `who-uses` or `move` as a stub and document it as real. Missing refs are `AE-REF-0001`. Unused textures are `AE-VAL-0501`. Actions are `aether-asset plan`.

## Commands

```text
aether-asset inspect <asset> --json
aether-asset import <src> --preset prop --dry-run --json
aether-asset validate <project> --changed-since <rev> --json
aether-asset fix <project> --dry-run --json
aether-asset plan <project> --json
aether-asset gameready <asset> --class prop --json
aether-validate validate <project> --json
aether-cook --input <dir> --output <out> --target pc_min_spec
aether-cook verify <pak>
aether-cook package --target pc_min_spec --input <dir> --output <dir>
aether-cook patch --base <old> --new <new> --output <patch>
aether-cook synth --output <dir> --mb 400
aether-cook symbolicate --report <crash.json> --symbols <file>
```

Exit codes: 0 ok, 1 errors, 2 usage. Schemas: `aether.asset.v1`, `aether.diag.v1`, `aether.rules.v1`. Catalog regen: `AETHER_DIAG_WRITE_CATALOG=1 cargo test -p aether-diag -- catalog_file_matches_registry --offline`.

Argv is parsed by hand in `crates/aether-assetkit/src/lib.rs`, `crates/aether-validate/src/lib.rs`, `crates/aether-host/src/bin/aether-cook.rs`. There is no clap. A new verb is a new match arm, and `studio_docs_name_only_real_cli_commands` will fail the docs if you rename one without editing them.

## Definition of done

- `cargo test -p aether-validate --test studio_kb` passes.
- `cargo test -p aether-validate` and `cargo test -p aether-diag` pass if you touched them.
- A dry-run JSON for the command you added is in the PR, produced by the binary.
- `budgets.json` and `Rules::standard` agree.
- You did not point `--rules` at `budgets.json`.

## Review checklist

- New codes are `AE-<AREA>-<NNNN>` with a summary a human can act on, in `codes.rs`, mirrored to `docs/diag/codes.json` by the catalog test.
- Presets on disk match `builtin_preset`.
- Cook still refuses Quest 3 and Vision Pro.
- `cook_latch` / `cook_seal` remain stubs. You did not document them as the ship path.

## Failures

A tool that exits 0 on a broken mesh is the failure mode. `report.ok` is false when any error-severity diagnostic exists. Warnings do not fail the process. Do not flip a warning to silence a test. `AE-IMP-0303` must stay a warning for unknown presets, not a crash, unless you mean to break every typo.

## Efficiency

Test the one crate. `studio_kb` is the doc contract. Do not run the visual gate for a CLI flag. Do not cook a game to prove `--dry-run`. Artists batch with `--json`. You do too.
