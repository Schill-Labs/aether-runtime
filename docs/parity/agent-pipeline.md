# wp/agent-pipeline: the asset pipeline usable end to end by an AI agent

Branch `wp/agent-pipeline`. Spec: `pipeline-plan.md` sections 4, 6 (W1, W2, W4) and 7. All numbers below were measured in a debug (`dev`) build on the build machine; a release build is faster.

## Status

| # | item | status | evidence |
|---|---|---|---|
| 1 | Pipeline as agent tools over MCP stdio and `POST /aether/call` | done | `crates/aether-host/src/pipeline_tools.rs` (tools `asset_inspect`, `asset_validate`, `asset_fix` with `dry_run`, `asset_plan`, `asset_gameready`, plus `asset_cook`). Registered with strict schemas in `mcp_schemas.rs`, routed in `app.rs` (`PIPELINE HOOK`). Tests: `agent_pipeline_e2e::the_tools_are_listed_and_callable_over_mcp`, `tool_inventory::the_six_agent_pipeline_tools_are_registered_with_strict_schemas`. |
| 2 | `native_ai_orchestrate_asset` calls the game-ready gate | done | `app.rs` `ai_orchestrate_asset_cmd`, stage 3b. Tests: `orchestrator_runs_the_gate_registers_hulls_and_reports_provenance`, `orchestrator_fails_a_degenerate_asset_with_coded_diagnostics_and_fixes`, `non_commercial_provenance_is_reported_with_a_top_level_warning`, and the updated `phase4_authoring_tests::ai_orchestrate_asset_...`. |
| 3 | String errors become Diagnostics at the tool boundary | done for the asset, cook, import and generation tools | `pipeline_tools::wrap_result`, called from `McpDispatcher::dispatch`. 13 new codes (below); `docs/diag/codes.json` regenerated. Test: `agent_pipeline_e2e::tool_failures_carry_code_severity_message_asset_and_fix`. |
| 4 | Tool honesty | done | The six named latch and seal tools were already removed from the code; a test keeps them out. The inventory is generated from code. No pipeline tool is `stub` (test). |
| 5 | Project-relative, forward-slash, sorted paths in JSON | done | `assetkit::rel_json`. Test: `aether-assetkit` `json_paths_are_project_relative_with_forward_slashes_from_any_spelling` (same bytes for three spellings of the project path, no checkout path, no backslash) plus the updated snapshots. |
| 6 | End-to-end test with zero manual steps | done | `agent_pipeline_e2e::generate_gameready_validate_cook_place_without_a_manual_step`, `a_broken_asset_fails_with_its_code_and_an_applicable_fix`. |

## 1. Dependency cycle: what was chosen and why

`aether-assetkit` depended on `aether-host`, so the host could not depend on it. Options: a new crate the host binary links (impossible while the new crate needs `asset_import` from the host), inverting the dependency by moving `asset_import` out of the host (a 3 000-line move that touches every other worker's branch), or moving the pure CLI library into the host. Chosen: the last. The library code (inspect, import, validate, fix, plan, gameready) moved with `git mv` to `crates/aether-host/src/assetkit/` and is public as `aether_host::assetkit`. `crates/aether-assetkit` keeps the `aether-asset` binary and re-exports the module (`pub use aether_host::assetkit::*`), so its tests and the CLI are unchanged. The host gained two dependencies that were already in the lock file (`aether-validate`, `parry3d`); `Cargo.lock` only changed in the dependency lists of the two workspace crates.

Tool contract: a tool reply is the `aether.asset.v1` document of the CLI command (`assetkit::run_in` is the same code path as `aether-asset ... --json`). An asset that fails its checks is a successful call with `ok:false` and coded diagnostics; a call that cannot run returns a failure envelope (item 3).

`asset_cook` runs the real `aether-cook` executable (found through `AETHER_COOK_BIN`, or next to the host executable) and `aether-cook verify`, and returns the cook summary with project-relative paths. A subprocess was chosen over linking because `run_cook` lives in a binary target that other workers are editing; the host is not rebuilt, and the cooker keeps its own rayon pool and memory.

## 2. Orchestrator

`native_ai_orchestrate_asset` now runs, after the glTF validator: `gameready::gate_file` (normalize, topology report, budget LOD, convex hulls, UV2, delight check, rig check), then the project rules (`aether-validate`) on the same file. Any error stops the run, rolls back the scene transaction and returns the failure envelope: the underlying coded diagnostics (each with its fix) plus `AE-GEN-0004`. The collider is the gate's convex hulls (`ParryWorld::add_convex_hull_points`, new, in `aether-core`), or its primitive box fit when the mesh has no volume. The trimesh collider is gone (`parry_triangles` is removed from the reply; `parry_hulls` and `parry_primitive` replace it). New optional argument `class` (default `prop`).

The reply carries `provenance` (and the old `ai_provenance`), `license_restriction` (null or `non_commercial`), a top-level `warning` string when the asset is non-commercial, `warnings` (diagnostic list including `AE-GEN-0701`), and `gate` (the gate report with stats).

## 3. Codes added (`aether-diag`, block `PIPELINE_CODES`)

`AE-IMP-0007` path escapes the project, `AE-COOK-0001` (was reserved, now used) cook failed, `AE-COOK-0002` input missing, `AE-COOK-0003` cooker executable missing, `AE-COOK-0004` bad target or option, `AE-COOK-0006` pak verify failed, `AE-COOK-0007` packaging failed, `AE-GEN-0001` bad orchestrator source, `AE-GEN-0002` provider failed, `AE-GEN-0003` stage failed, `AE-GEN-0004` gate or rules rejected the asset, `AE-GEN-0005` tool arguments rejected, `AE-GEN-0006` unclassified pipeline tool failure, `AE-GEN-0701` non-commercial licence.

Failure shape (MCP `isError` text, and over HTTP the `error` string plus a `diagnostic` object): `{ok:false, schema, tool, code, severity, message, asset, fix, diagnostics:[...], report}`. The first error is lifted to the top-level `code`, `severity`, `message`, `asset`, `fix`. Wrapped tools: `asset_*`, `native_import_asset`, `native_import_pack`, `native_import_ptex`, `native_asset_meta`, `native_asset_registry`, `native_cook_and_package`, `native_ai_orchestrate_asset`, `native_ai_generate_asset`, `native_ai_poll_asset`, `native_pack_atlas`, `native_greybox`, `import_asset`, `list_imported`, `convert_*`, `import_paid_pack`. Legacy strings that match no finer pattern get `AE-GEN-0006`; what remains of the old free-form `String` errors is every other tool outside the pipeline.

## 4. Tool honesty

- `cook_latch`, `build_latch`, `ship_latch`, `vault_latch`, `cook_seal`, `ship_artifact` were stubs that echoed hashes. They were already removed from `crates/aether-agent` before this branch (the old inventory marks them `removed_in_this_change`); this branch keeps them removed and adds a test that fails if any is registered again. The real replacements are `asset_cook` (incremental cook, pak write, pak verify) and the existing `native_cook_and_package`.
- `docs/agent/tool_inventory.json` is generated by `crates/aether-host/tests/tool_inventory.rs` from `tools/list`, with handlers found by scanning the dispatch arms (no line numbers, so unrelated edits do not churn it), so it cannot drift: the test compares the file with the generated text. Classes and notes of tools the audit read are carried over; tools the audit never read are `unaudited` (48 of them, none is a pipeline tool); removed tools are `removed`. The test fails if any pipeline tool is `stub` or `unaudited`.
- Stubs that remain and are not pipeline tools: `capture_frame` and `native_insights_profiler`. Not touched.

## 5. Paths

`assetkit::rel_json` prints the path relative to the project folder (the folder `run_in` was given, else the nearest `aether.rules.json` or `presets/import`, else the file's folder), with `/`, and `.` for the project itself. All `asset`, `project`, `path`, `meta` fields and the path in messages use it. Lists were already sorted (assets by path, diagnostics by code); the new test checks identical bytes for three spellings of one project path.

## 6. Measured numbers

Reproduce (PowerShell, debug build, `cargo build -p aether-assetkit -p aether-host --bin aether-asset --bin aether-cook`):

| measure | target | result |
|---|---|---|
| `aether-asset validate tests/fixtures/validate_project --json` (12 assets), wall time, 3 runs | under 10 s | 0.93 s cold, then 0.02 s and 0.02 s; the three JSON files are byte-identical |
| One-asset recook: 12 meshes of 6 400 triangles, change one, `aether-cook --input assets --output out` | under 5 s | 0.55 s (11 of 12 assets from the derived-data cache, 1 cooked); unchanged recook 0.07 s; cold cook of all 12, 0.69 s |

`validate` exits 1 on that fixture because it is deliberately dirty. The e2e test checks the incremental behaviour itself (`assets_cooked == 1`, `warm_skip` when nothing changed); it does not assert timings.

## Not done / limits

- `asset_cook` needs the `aether-cook` executable next to the host (or `AETHER_COOK_BIN`). If it is missing the tool fails with `AE-COOK-0003` and the fix `build_cook`.
- `native_import_asset` and the other legacy import replies still print the absolute `source_path` the caller passed in; only the `aether.asset.v1` documents and the failure envelopes are project-relative.
- The gate result is not applied to the placed mesh: the orchestrator imports the original asset (keeping its materials and textures) and uses the gate's hulls, LOD counts and diagnostics. Auto fixes are offered, not applied; an agent runs `asset_gameready` with `apply` or `asset_fix` and calls again.
- 48 registered tools outside the pipeline are still `unaudited` in the inventory (audio, build, defs, input, inventory, ui, world families).

## Test and lint results

- `aether-diag` 5 passed, `aether-validate` 2 unit + 6 integration passed, `aether-assetkit` 7 CLI + 6 game-ready passed.
- `aether-host` lib 155 passed (`--test-threads=1`); integration targets `tool_inventory` 5, `agent_pipeline_e2e` 7, `phase4_authoring_tests` 4, `cook_and_cli_tests` 4 passed. A full `cargo test -p aether-host -- --test-threads=1` before the last lint edits had every target passing except the two the branch then fixed.
- `cargo clippy --offline --locked -j 2 --workspace --all-targets -- -D warnings`: clean for every crate this branch touches. Two failures exist outside it and are not touched here: `aether-player` test target (`LoadedPak` initializer in `server.rs` misses `anim_assets` and `audio`) and `aether-render` test `shadow_maps_gpu` (`chunks_exact(4)` lints). Both come from the merged base.
