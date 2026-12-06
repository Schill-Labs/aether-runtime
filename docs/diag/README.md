# Aether diagnostics (`aether.diag.v1`)

Agents driving import, cook, and validate need a code, not a paragraph. `aether-diag` is that contract. `docs/diag/codes.json` is the catalog, generated from `crates/aether-diag/src/codes.rs`. Do not hand-edit the JSON.

## Wire format

A [`Report`](../../crates/aether-diag/src/lib.rs) is one JSON document:

- `schema` is always `aether.diag.v1`.
- `ok` is false when any diagnostic has severity `error`.
- `diagnostics` is an array. Every key is present. Unknown values are `null`.
- `stats` is an object. The crate fills `errors`, `warnings`, and `infos`.

A diagnostic:

| field | meaning |
|---|---|
| `code` | Stable id `AE-<AREA>-<NNNN>`. Areas: `IMP`, `VAL`, `COOK`, `GEN`, `REF`, `ART`, `LVL`. |
| `severity` | `error`, `warning`, or `info`. It must match the catalog. |
| `message` | One line, for a person. |
| `asset` | Path or asset id the caller passed. Not canonicalized. |
| `entity` | Scene entity id, when the finding is about one entity. |
| `span` | Location inside the asset, such as `part[0].normal` or `mesh 0 primitive 0 attribute POSITION accessor`. |
| `fix.kind` | Registered hint. `fix.auto` means a later fixer may apply it. |
| `fix.args` | Object of arguments for that kind. |
| `docs` | `docs/diag/codes.json#<code>`. |

Struct fields serialize in declaration order. Objects built with `serde_json::json!` sort keys alphabetically (`serde_json`'s map). Both orders are stable. Deserialization rejects an unknown code, an unknown fix kind, a severity that disagrees with the catalog, and a `Report.ok` that disagrees with the diagnostics.

## Adding a code

1. Add one row to a `codes!` block in `crates/aether-diag/src/codes.rs`. Import, cook, and generation rows go in `BASE_CODES`. Validation rows go in `VALIDATE_CODES` (the C2 block). Binary FBX rows go in `FBX_BINARY_CODES`. Art generation rows go in `ART_CODES`. Do not interleave blocks.
2. Regenerate the catalog: `AETHER_DIAG_WRITE_CATALOG=1 cargo test -p aether-diag -- catalog_file_matches_registry --offline`.
3. Emit it with `Diagnostic::new(&codes::YOUR_CODE, "one line")`. Do not invent an id at the call site.

Reserved rows (C2, C4, C5, cook) are already in the table so later packages do not collide:

| code | owner |
|---|---|
| `AE-IMP-0301` | C4 reimport override hid a changed source value |
| `AE-COOK-0001` | cook, when wp/ship adopts this crate |
| `AE-GEN-0201` | C5 degenerate triangles. Emitted by the game-ready gate. |
| `AE-GEN-0410` | C5 lightmap UV below the ship threshold. Emitted by the game-ready gate. |

`AE-VAL-0201` and `AE-REF-0001` are in use by `aether-validate`. Native FBX uses `AE-IMP-0610` through `AE-IMP-0613`. The asset graph emits `AE-REF-0002` through `AE-REF-0009`. `AE-ART-*` is the artgen block (`docs/pipeline/ARTGEN.md`). `AE-LVL-*` is the greybox level block emitted by `aether-design` (`docs/design/GREYBOX.md`). Free ranges for new rows: other `AE-VAL-*`, `AE-COOK-*` except `0001`, `AE-GEN-*` except `0201` and `0410`, `AE-REF-*` except `0001`–`0009`, unused `AE-IMP-*` numbers except `0610`–`0613`, unused `AE-ART-*` numbers, and `AE-LVL-*` from `0012` up.

`fix.auto: true` today includes `resize_texture`, `recompute_normals`, `drop_degenerate_tris`, `set_texture_dim_pot`, `decimate_to_budget`, `adjust_albedo_levels`, `snap_metalness`, `rescale_to_meters`, `rotate_up_axis`, and `generate_lods`. Other kinds are hints.

## Import adoption

`import_asset` still returns `Result<ImportedScene, String>`. `import_asset_diag` returns `ImportDiag { scene, report }` on every call, including a clean import (`scene: Some`, `report.ok: true`). `scene` is `None` only when the legacy importer returned an error string. Audits of a parsed scene stay on that same report:

- non-finite normals → `AE-IMP-0401` (error)
- zero-area triangles → `AE-IMP-0402` (error)
- `ImportOptions.max_texture_dim` is not a power of two, but cook can encode it (the side is non-zero and the 4-pixel pad plus RGBA byte count fit) → `AE-IMP-0403` (warning, fix `set_texture_dim_pot`)
- that target overflows the pad or the byte count → `AE-IMP-0404` (error)

`max_texture_dim == 0` means no cap and is not a cook size, so it emits neither code. A power-of-two target emits neither code. Cook's BC path (`pad_to_multiple_of_4_rgba8` in the cook binary, `div_ceil(4)` in `asset_cook`) accepts any other positive size.

## Not wired yet

Cook, MCP, and `app.rs` still speak strings. Validate is the `aether-validate` crate (`docs/pipeline/VALIDATION.md`). C3 (`aether-asset`) and C4 (import presets) consume this crate. C5 adds the `AE-GEN` block and the game-ready gate (`docs/pipeline/GAMEREADY.md`).
