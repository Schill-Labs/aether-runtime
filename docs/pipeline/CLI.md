# `aether-asset` (C3)

One binary, `aether-asset`, from the `aether-assetkit` crate. It inspects, imports, validates, fixes, plans, and runs the [game-ready gate](GAMEREADY.md). It does not cook.

```text
aether-asset inspect <asset> [--json]
aether-asset import <src> [--preset <name>] [--dry-run] [--json]
aether-asset validate <project> [--rules <file>] [--changed-since <git-rev>] [--json]
aether-asset fix <project|asset> [--codes AE-VAL-0402,AE-VAL-0403] [--dry-run] [--json]
aether-asset plan <project> [--rules <file>] [--json]
aether-asset gameready <asset> [--class <name>] [--apply] [--json]
```

No arguments, or `--help`, prints this usage and exits 0.

## Paths and the agent tools

Every path in a `--json` document (and in its messages) is relative to the project folder, with forward slashes, on every OS. The project folder is the nearest folder holding `aether.rules.json` or `presets/import`, else the file's own folder, and prints as `.`. The same project therefore gives the same bytes on Windows, Linux and macOS, from any working directory.

The code of this CLI lives in `aether_host::assetkit` (the `aether-assetkit` crate only holds the binary and re-exports it). The host's agent tools call the same functions:

| tool | CLI equivalent |
|---|---|
| `asset_inspect {path}` | `aether-asset inspect <path> --json` |
| `asset_validate {path?, rules?, changed_since?}` | `aether-asset validate <path> --json` |
| `asset_fix {path, codes?, dry_run?}` | `aether-asset fix <path> --json` |
| `asset_plan {path?, rules?}` | `aether-asset plan <path> --json` |
| `asset_gameready {path, class?, apply?}` | `aether-asset gameready <path> --json` |
| `asset_cook {input?, output?, target?, config?, no_cache?, force?, verify?}` | `aether-cook --input ... --output ...`, then `aether-cook verify` |

A tool reply is the same `aether.asset.v1` document. An asset that fails its checks is a successful call with `"ok": false` and coded diagnostics. A call that cannot run (path outside the project, missing cooker) fails with a JSON envelope `{ok:false, code, severity, message, asset, fix, diagnostics, report}`; over HTTP `POST /aether/call` it arrives as `error` (string) plus `diagnostic` (object).

## Exit codes

| code | when |
|---|---|
| 0 | The command finished and its diagnostic report has no errors. Warnings are allowed. |
| 1 | The report has at least one error. `--dry-run` still returns 1 when the project has errors, and it does not write. |
| 2 | Usage or IO: unknown command or flag, missing flag value, path does not exist, or a read/write failed. |

`--json` prints one document and nothing else. The document schema is `aether.asset.v1`. The `report` field is [`aether.diag.v1`](../diag/README.md) (`schema`, `ok`, `diagnostics`, `stats`). Field order is the struct order below. Absent optional values are `null`.

A usage failure (`--json`) is:

```json
{
  "schema": "aether.asset.v1",
  "command": "validate",
  "ok": false,
  "error": "unknown flag --nope",
  "report": { "schema": "aether.diag.v1", "ok": true, "diagnostics": [], "stats": { "errors": 0, "infos": 0, "warnings": 0 } }
}
```

`command` is the first positional, or `usage` when there is none.

## inspect

Reads one file. Does not write.

| field | meaning |
|---|---|
| `asset` | The path argument. |
| `type` | `mesh`, `texture`, `audio`, `level`, or `material`. Sidecar `kind` wins. |
| `triangles`, `vertices` | From `aether_host::asset_import::import_asset`. `null` when that import fails. Images are `0`. |
| `materials` | Imported part names, sorted. |
| `textures` | `{name, width, height}`. Host images are `image[0]`, `image[1]`, …. A mesh with no maps still lists the importer's placeholder images. |
| `lods` | `{level, path, triangles}`. Level 0 is this file. `Name_LOD1` siblings of the same extension follow. Sibling triangle counts are `null`. |
| `bounds` | `{min, max}`, metres, 6 decimal places. `null` components when there is no mesh. |
| `settings` | Effective import fields in catalog order: `{field, value, source}`. |
| `derived_key` | 64 lowercase hex chars. `aether_core::import_preset::derived_key` of the sidecar, or of the type default when there is no sidecar. |
| `report` | Setting faults and import failures. |

`source` is the layer that won, first match: `override`, `asset`, `folder` (`_import.json`), `preset` (value differs from the type default, or a resolved value that is not the default), `default`.

glTF and GLB triangle counts are copied onto `aether_validate::ProjectAsset` before the triangle-budget rule runs. `None` used to skip that rule. OBJ counts still come from `aether-validate` itself.

## import

`<src>` is one file the host importer accepts (glTF, GLB, OBJ, FBX, USD, STL, PLY, map, LDtk, Tiled, wav, flac, ogg, opus).

The real command calls `reimport_asset_with` and writes `<src>.aether.meta`. A second run keeps the same `asset_id`, `source_hash`, and sidecar bytes. `--preset` is `ImportRequest.preset` (`hero`, `prop`, …).

`--dry-run` does not call reimport and writes zero files. `asset_id`, `source_hash`, and `meta` are `null`. `derived_key` is the key of the current sidecar, or the type default when there is none.

| field | meaning |
|---|---|
| `dry_run` | `true` when nothing was written. |
| `preset` | The `--preset` name, or `null`. |
| `asset_id` | UUID from the sidecar. |
| `source_hash` | SHA-256 hex of the source bytes. |
| `derived_key` | Cook content key. |
| `meta` | Sidecar path, or `null` on a dry run. |
| `report` | Reimport diagnostics. |

A single image file is `AE-IMP-0003`. `import_asset` has no single-file image arm, and this crate does not add one. No sidecar is written in that case.

## validate

Wraps `aether_validate::validate_project` with the same `--rules` and `--changed-since` flags. Exit 0 when `report.ok` is true, 1 when it is false, 2 when the library reports usage (missing path, bad rules, bad git rev).

On a directory, glTF and GLB files are measured with `import_asset` and checked with `aether_validate::evaluate`. Their triangle counts are set. Materials, degenerates, and manifold stay `null`, so those rules stay skipped. `--changed-since` uses the same git set as `aether-validate` (the helper is private there, so this crate runs the same two git commands).

| field | meaning |
|---|---|
| `project` | The path argument. |
| `report` | Merged `aether.diag.v1` report. |

Without `--json`, the text form is the diagnostic report's display.

## fix

Runs validate, then applies every `fix.auto` entry that has an applier. `--codes` is a comma-separated list; only those codes are considered. `--dry-run` computes the new bytes and writes nothing.

Appliers, in this order, per file:

| fix | code | what it writes |
|---|---|---|
| `drop_degenerate_tris` | `AE-VAL-0402` | Drops zero-area OBJ triangles. Same test as `aether-validate` (cross product under `1e-12`). |
| `rotate_up_axis` | `AE-VAL-0404` | OBJ `v` and `vn`. Z-up → `(x, z, -y)`, X-up → `(-y, x, z)`, into Y-up. |
| `rescale_to_meters` | `AE-VAL-0403` | Scales OBJ `v` so the largest extent lands on `min_m` or `max_m` from the diagnostic. |
| `adjust_albedo_levels` | `AE-VAL-0301`, `AE-VAL-0302` | Shifts a P3 PPM so the mean sits on the near end of the albedo range. |
| `snap_metalness` | `AE-VAL-0303` | P3 PPM. `_M` snaps red, `_ORM` snaps blue, to 0 or 255 when the texel is outside the tolerance. |
| `generate_lods` | `AE-VAL-0405` | Writes `Name_LOD1.obj`, `Name_LOD2.obj`, … until `min` levels, each at half the previous triangle ratio, through `simplify_mesh_lod`. The source file is not rewritten. |
| `build_collision` | `AE-GEN-0301` | Writes `<file>.collision.json` for each source OBJ that does not already have one. Box, sphere, or capsule fit, plus at most 16 convex hulls. LOD siblings are skipped. |

`decimate_to_budget` and `resize_texture` are still `skipped` with reason `no applier`. An applier that cannot parse the file, or that would not change bytes, is `skipped` and not reported as applied. `generate_lods` and `build_collision` count as applied when they would write a sibling, including on `--dry-run`.

A successful write replaces the file via a sibling temp file. If a `.aether.meta` already exists, its `source_hash` is refreshed. Fix does not create a sidecar.

| field | meaning |
|---|---|
| `dry_run` | `true` when nothing was written. |
| `applied` | `{asset, code, fix}` for appliers that changed bytes. On a dry run these are the changes that would land. |
| `skipped` | `{asset, code, fix, reason}`. |
| `report` | The report after the writes. On a dry run, the report from before. |
| `ok` | `report.ok`. |

## plan

No writes. Actions are sorted by kind (`import`, `fix`, `lod`, `collision`), then asset, then code.

| kind | when |
|---|---|
| `import` | A file `import_asset` accepts has no `.aether.meta`. `preset` is the type default (`mesh`, `texture`, `audio`, `level`, `material`). |
| `fix` | An auto fix other than `generate_lods`. |
| `lod` | `generate_lods` (`AE-VAL-0405`). `fix` builds the LOD files. |
| `collision` | A source OBJ has no `<file>.collision.json`. `code` is `AE-GEN-0301`. This action is not a validate finding. |

```json
{
  "schema": "aether.asset.v1",
  "command": "plan",
  "ok": false,
  "project": "game",
  "actions": [
    {"kind": "import", "asset": "SM_Crate.obj", "preset": "mesh", "code": null, "fix": null},
    {"kind": "fix", "asset": "SM_Crate.obj", "preset": null, "code": "AE-VAL-0402", "fix": "drop_degenerate_tris"},
    {"kind": "lod", "asset": "SM_Crate.obj", "preset": null, "code": "AE-VAL-0405", "fix": "generate_lods"},
    {"kind": "collision", "asset": "SM_Crate.obj", "preset": null, "code": "AE-GEN-0301", "fix": "build_collision"}
  ],
  "report": { "schema": "aether.diag.v1", "ok": false, "diagnostics": [], "stats": { "errors": 0, "infos": 0, "warnings": 0 } }
}
```

`ok` follows the report. A project that only needs imports and LOD warnings can still be `ok: true` when those warnings are the only findings, and the actions are still listed.

## Limits

- No cook passthrough.
- Single-file PNG/JPG import is not in the host's `import_asset` match. Inspect decodes images; import returns `AE-IMP-0003`.
- glTF class-from-sidecar tags are not applied. `meta_class` is not reachable outside `aether-validate`. Folder and asset rules still apply.
- Fix rewrites OBJ and P3 PPM only. LOD and collision appliers also write sibling files next to an OBJ. Other containers are `skipped`.
- Sibling LOD triangle counts are not measured.

## gameready

`aether-asset gameready <asset> [--class <name>] [--apply] [--json]`

Runs the gate in [GAMEREADY.md](GAMEREADY.md). `--class` defaults to `prop` and must be a key of `aether-validate`'s triangle budgets (`prop`, `hero`, `character`, `foliage`, `ui`, `default`). `--class` and `--apply` on any other command are exit 2.

OBJ is read directly. Other extensions go through `import_asset`. Diagnostics describe the mesh as it arrived, so a centimetre mesh still reports `AE-GEN-0101` after a successful `--apply`. Exit 1 in that case. `stats` on the report carries `budget`, `lod_triangles`, `hulls`, `extent_m`, `humanoid_coverage`, `uv2_quality`, `uv2_shipped`, and `hash`.

`--apply` rewrites an OBJ in place (other formats get `<stem>_Gameready.obj` (a name the default naming rule accepts)), writes `<file>.collision.json`, and writes `<file>.uv2.json` only when lightmap UVs cleared the threshold.
