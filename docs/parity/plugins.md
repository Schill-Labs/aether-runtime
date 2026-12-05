# Parity: plugin system (X1)

Unreal reference: Plugins (`.uplugin`, modules, Plugin Browser, hot reload / Live Coding).

## What exists
- Manifest `aether-plugin.json`: id, semver, engine range, dependencies with constraints (optional ok), capabilities, per-target/OS gating, entry points.
- One `PluginRegistry` with three tiers: static Rust, native C-ABI (Windows/unix, ABI v2 plus legacy v1), sandbox slot for X2.
- Host API: log, tick systems, agent/MCP tools, scene read/write by handle, asset importers. Editor and `aether-player` init, tick, and shut down in reverse dependency order.
- Backtracking semver resolver with clear errors, `aether-plugins.lock`, per-project persisted enable/disable (`aether-plugins.json`), capability enforcement (declared ∩ granted) with tests.
- State-preserving hot reload via shadow copy, `save_state`/`load_state`, rollback on failure; reload time measured and shown.
- Ed25519 signing (verifier moved from `license.rs` to `aether_core::plugin::sign`; license behaviour unchanged). Unsigned plugins need `allow_unsigned`.
- `aether-plugin-sdk` crate with generated C header; sample native plugin built and exercised in an integration test (load, tick, hot reload, unload); sample static plugin (`aether.stats`).
- Studio Plugins panel (`plugins_panel.rs`); agent tools `native_plugins_list/reload/enable/disable`, `native_plugin_call`.
- WASM claims removed: there is no WASM tier.

## Where it differs from Unreal
- Better: capability-gated host API, fault isolation per plugin and its dependents, signed packages, lockfile, rollback on failed reload.
- Gaps that are by design of other packages: sandbox tier (X2), engine scheduler registration (WP1; a shim runs plugin systems meanwhile).
- Native plugins are Rust/C only; no module-level C++ build integration.

## Verification
Unit tests in `aether-core::plugin::*`, `crates/aether-plugin-sdk/tests/native_plugin.rs`, `aether-player` plugin_host test, studio `plugins_panel` test, license tests.
