# Asset graph

`aether-assetgraph` answers who uses an asset, then renames it without leaving a stale path. Assets are keyed by the `.aether.meta` UUID from [`AssetRegistry`](../../crates/aether-core/src/asset_meta.rs). The content library stays a second index: this crate reads `Content/library.json` (the file `ContentLibrary::save_index` writes) and joins a row when that file's sidecar has the same UUID. Neither registry is removed.

OBJ and MTL references come from [`aether_validate::load_assets`](../../crates/aether-validate/src/project.rs), the same scan `aether-asset validate` uses. Scene JSON, `.aether` text, glTF `images`/`buffers` URIs, and content-library texture keys are read here.

Diagnostics are [`aether_diag`](../diag/README.md). `AE-REF-0001` is the existing missing-reference code. `AE-REF-0002` through `AE-REF-0009` are the asset-graph block in `crates/aether-diag/src/codes.rs`.

## Commands

```text
aether-assetgraph graph <project> [--json]
aether-assetgraph who-uses <project> <id-or-path> [--json]
aether-assetgraph missing <project> [--json]
aether-assetgraph orphans <project> [--json]
aether-assetgraph migrate-guids <project> [--json]
aether-assetgraph move <project> <src> <dst> [--dry-run] [--json]
```

Exit codes match `aether-asset`: 0 when the report has no errors, 1 when it has an error, 2 for usage or IO (including a move that rolled back). Orphans are warnings (`AE-REF-0002`), same idea as `AE-VAL-0501`, so `orphans` exits 0 and the list is in the document. Scenes are roots and are not orphans. `who-uses` and `dependencies` are direct edges, not the transitive closure.

`--json` prints one `aether.assetgraph.v1` document. `report` inside it is `aether.diag.v1`. Lists are sorted by UUID string, then path.

## GUID refs

`migrate-guids` reads path refs in `*.scene.json`, `*.mat.json`, `*.prefab.json`, and `.aether` text. When the path resolves, it writes the UUID and leaves the path as a hint (`guid` next to `path`, or `asset_id` next to `asset_path` / `texture`). A second run does not rewrite those files. A path that does not resolve stays path-only (`AE-REF-0005`) and still loads.

`.aether` audio is the exception: `AudioSourceRef` has no `asset_id`, and the parser rejects unknown keys. Adding the field would edit `app.rs`, which this change does not touch. Audio paths are still edges, and `move` rewrites the quoted path. JSON scenes do store an audio `guid`.

## Move

`plan_move` lists every rewrite and rename. `apply_move` runs rewrites, then renames the file and its `.aether.meta`. The UUID does not change. On a failed step it restores the previous bytes and names. `--dry-run` only returns the plan. `fail_before_step` is a test hook, not a CLI flag.
