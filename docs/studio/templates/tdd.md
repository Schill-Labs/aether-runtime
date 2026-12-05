# Technical design

One system. If the change is a function, skip this and write the code.

## Problem

What the player or the agent can do after the change, and which call proves it (`aether.call` name, or a CLI).

## Where it lives

Crate and module. Gameplay stays in `aether-core`. Rendering stays in `aether-render`. Import and the game-ready gate stay in `aether-assetkit` and `aether-validate`. Diagnostics stay in `aether-diag` (`AE-*` codes). Do not add a parallel cooker beside `aether-cook` / `crates/aether-render/src/asset_cook.rs`.

## Budget

Tier from `budgets.json`. This system's fraction of `1000/fps` (see `guidance.frame_split_fraction`). What it must not allocate: extra dynamic lights past `max_dynamic_lights`, extra audio voices past 64, extra net bytes past 1400 per client per tick, extra jiggle chains past 32.

## Data

Inputs, outputs, and the hash that proves them (`world_hash`, gameready `stats.hash`, cook cache key). Y-up, metres, glTF channels if it touches meshes.

## Failure

Which `AE-*` code, or which new code, fires on bad input. Validation at the file and network boundary stays. Do not swallow a cook or import error into a warning to keep a demo green.

## Test

The one `cargo test -p <crate>` filter that covers the change. Not the workspace. Name a fixture under `tests/fixtures/` or `crates/<crate>/tests/` if the change needs one.

## Out

What this design will not build. In particular it will not add a texel-density gate, a draw-call gate, or an asset-graph command unless `budgets.json` and the crates grow those together.
