# AetherEngine Opaque-Box E2E Test Suite

## Overview & Philosophy
The `tests/e2e/` suite provides opaque-box, requirement-driven end-to-end verification across **Legacy Features F1–F23** (`285` tests) and **Production Pipeline Features P01–P17** (Phases 0–3), organized into **4 tiers**:
- **Opaque-box & requirement-driven**: Tests interact exclusively through public CLI flags, HTTP/WebSocket/MCP endpoints, stdio JSON-RPC, `.aether`/`.aether.meta`/`.aetherport`/`.apak`/`provenance_manifest.json` artifacts, SaaS endpoints, and release outputs.
- **Zero third-party Python dependencies**: Strictly Python 3.12+ standard library only (`pip install` is never required).
- **4-Tier Methodology**:
  - **Tier 1**: Isolated happy-path functional verification (`>= 5` per feature `F1`–`F23` and `P01`–`P17`).
  - **Tier 2**: Boundary values, negative inputs, malformed payloads, and fault-injection edge cases (`>= 5` per feature).
  - **Tier 3**: Pairwise cross-feature integration workflows.
  - **Tier 4**: End-to-end production pipeline and AAA game authoring/rendering/gameplay/shipping workflows.

---

## Prerequisites & Tool Discovery
`tests/e2e/lib/env.py` (`discover_binaries`) resolves engine binaries and toolchain utilities automatically without modifying user config:
- **Cargo target roots** (searched in order, `release/` then `debug/`, falling back to `PATH`):
  1. `$env:CARGO_TARGET_DIR`
  2. `<engine_parent>/target` (e.g., `C:\Users\mikes\Projects\AetherEngine\target`)
  3. `<engine_root>/target`
- **Engine binaries**: `aether-host.exe`, `aether-studio.exe`, `aether-player.exe`, `aether-bench.exe`, `aether-cook.exe`.
- **Pipeline & SDK tools**:
  - `dxc.exe` (`PATH` -> `$env:VULKAN_SDK\Bin\dxc.exe` -> `C:\Program Files (x86)\Windows Kits\10\bin\*\x64\dxc.exe`)
  - `signtool.exe` (`PATH` -> `C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe`)
  - `blender` (`BLENDER_BIN` -> `PATH` -> `C:\Program Files\Blender Foundation\Blender 5.2\blender.exe`)
  - `ffmpeg`, `ollama`, `gltf_validator`, `npm.cmd`, `node`, `cargo`, `powershell`, `curl`
  - `forge3d` directory, `saas/server.mjs`, `scripts/vo_facs_worker.py`, `scripts/blender_export_headless.py`

`probe_capabilities(binaries)` inspects available binaries/CLIs, HTTP/WebSocket routes (`/api/profiler/frame`, `/ws/viewport`), MCP `tools/list` / `resources/list`, and `saas/server.mjs` health once per test run.

---

## Directory Layout
```text
engine/tests/e2e/
├── README.md                                       # Suite documentation
├── run_e2e.py                                      # Main CLI runner & JSON reporter
├── test_selfcheck.py                               # Harness, mock server, fixture & CLI self-tests
├── lib/
│   ├── __init__.py
│   ├── registry.py                                 # Test registration, tier/feature filters, progressive/strict runner
│   ├── env.py                                      # Binary discovery, capability probing, IsolatedEnv sandbox
│   ├── clients.py                                  # HostHttpClient, WebSocketClient (RFC 6455), CookProcess, McpStdioClient, AgentStdioClient, SaasClient
│   ├── mock_servers.py                             # Local HTTP BYOK mock servers + MockComfyUiServer / MockForge3dServer + fault injection
│   └── inspectors.py                               # .apak, aeth_lic, .aether.meta, provenance_manifest, WAV/FACS, GLB, .aether, PE & leak auditors
├── fixtures/
│   ├── __init__.py
│   └── generators.py                               # Deterministic GLB/invalid-glTF, WAV/FLAC/OGG/OPUS, Ink/Yarn, MAP/LDtk/TMJ, PNG16/Splatmap, .aether/.meta fixtures
├── tier1/                                          # 125 isolated happy-path tests (5 modules)
│   ├── test_t1_f01_f05_core_editor.py
│   ├── test_t1_f06_f10_render.py
│   ├── test_t1_f11_f14_ai_mcp_byok.py
│   ├── test_t1_f15_f19_gameplay_audio.py
│   └── test_t1_f20_f23_migration_shipping_saas.py
├── tier2/                                          # 118 boundary & negative tests (5 modules)
│   ├── test_t2_f01_f05_core_editor.py
│   ├── test_t2_f06_f10_render.py
│   ├── test_t2_f11_f14_ai_mcp_byok.py
│   ├── test_t2_f15_f19_gameplay_audio.py
│   └── test_t2_f20_f23_migration_shipping_saas.py
├── tier3/                                          # 30 pairwise cross-feature tests (3 modules)
│   ├── test_t3_core_render_pairs.py
│   ├── test_t3_ai_editor_migration_pairs.py
│   └── test_t3_gameplay_shipping_saas_pairs.py
└── tier4/                                          # 12 end-to-end AAA workflow tests (3 modules)
    ├── test_t4_ai_studio_rendering.py
    ├── test_t4_gameplay_migration.py
    └── test_t4_shipping_net_saas_release.py
```

---

## CLI Usage (`run_e2e.py`)

Run from `C:\Users\mikes\Projects\AetherEngine\engine`:

| Flag | Default | Description |
|---|---|---|
| `--tier` | `all` | Tier filter: `1`, `2`, `3`, `4`, comma-separated (e.g. `1,2`), or `all` |
| `--feature` | `None` | Feature filter `F1`..`F23` and/or `P01`..`P17` (shorthand `P1`..`P9` accepted; repeatable and/or comma-separated) |
| `--suite` | `all` | Suite filter: `all`, `legacy` (`F1`..`F23`), or `pipeline` (`P01`..`P17`) |
| `--mode` | `progressive` | Execution gating mode: `progressive` or `strict` |
| `--self-check` | `False` | Run harness self-tests (`tests/e2e/test_selfcheck.py`) |
| `--list` | `False` | List discovered tests matching `--tier` and `--feature` filters and exit `0` |
| `--report-json` | `None` | Write structured JSON execution summary to `<path>` |
| `--host-url` | `None` | Optional external `aether-host` URL for explicit inspection |
| `--timeout` | `30.0` | Default per-test/subprocess timeout in seconds |
| `--tests-root` | `None` | Optional directory containing `tier1/`..`tier4/` test modules (default: `tests/e2e`) |
| `-v`, `--verbose` | `False` | Print per-test progress, timings, skip/failure messages, and tracebacks |

### Examples
```powershell
# 1. Verify harness self-check (registry, CLI, IsolatedEnv, mock BYOK, SaaS/inspectors)
python tests/e2e/run_e2e.py --self-check -v

# 2. List all discovered tests without launching engine binaries
python tests/e2e/run_e2e.py --list

# 3. Run full suite in progressive mode (M1-M6 development gate) and save JSON report outside repo
python tests/e2e/run_e2e.py --tier all --mode progressive -v --report-json C:\temp\e2e_progressive.json

# 4. Run targeted Tier 1 tests for F1, F3, P01, and P05
python tests/e2e/run_e2e.py --tier 1 --feature F1,F3,P01,P05 --mode progressive -v

# 5. Run only the Phase 0-3 pipeline suite in strict mode (M6 release gate)
python tests/e2e/run_e2e.py --suite pipeline --tier all --mode strict -v --report-json C:\temp\e2e_pipeline_strict.json

# 6. Run full suite in strict mode (final acceptance gate)
python tests/e2e/run_e2e.py --tier all --mode strict -v --report-json C:\temp\e2e_strict.json
```

---

## Statuses, Exit Codes & Progressive vs Strict Semantics

### Per-Test Statuses
- `PASS`: Test executed and all assertions passed.
- `FAIL`: Test executed and raised `AssertionError`.
- `SKIP_PENDING_IMPL`: Test requires a milestone capability not yet present (`tc.requires` missing in `Capabilities`, or test raised `SkipPendingImpl`). Never silently reported as `PASS`.
- `ERROR`: Test raised an unexpected non-assertion exception (e.g., process crash, timeout, I/O error).

### Exit Codes
- `0`: Zero `FAIL` and zero `ERROR` (and in `--mode strict`, zero `SKIP_PENDING_IMPL`).
- `1`: One or more `FAIL` or `ERROR` results, or one or more `SKIP_PENDING_IMPL` results when `--mode strict` is active.
- `2`: Invalid CLI arguments (e.g., invalid `--tier`, unknown `--feature`, or non-existent `--tests-root` directory).

### Progressive vs Strict Mode
- **`--mode progressive`** (M0–M5 development gate): Runs every test whose milestone dependencies are available and records unimplemented milestone targets as `SKIP_PENDING_IMPL` with exit code `0`, while failing immediately (`exit 1`) on any regression (`FAIL`/`ERROR`) in implemented surfaces.
- **`--mode strict`** (M6 final acceptance gate): Treats `SKIP_PENDING_IMPL` as a failing outcome (`exit 1`). Final acceptance requires `--tier all --mode strict` to exit `0` with `FAIL=0, SKIP_PENDING_IMPL=0, ERROR=0` (across all `285` legacy `F1`–`F23` tests and all `P01`–`P17` pipeline tests).

---

## Isolation Guarantees
Every test uses `IsolatedEnv` (`tests/e2e/lib/env.py`) and ephemeral loopback networking so host user state and running services remain untouched:
- **Sandboxed paths**: `LOCALAPPDATA`, `APPDATA`, `XDG_CONFIG_HOME`, `HOME`, `USERPROFILE`, `AETHER_ENTITLEMENTS_PATH`, `FORGE3D_HOME`, and `PSModuleAnalysisCachePath` are redirected into a per-test temporary root (`tempfile.mkdtemp`).
- **Scrubbed credentials, URLs & overrides**: `STRIPE_*` variables are blanked; `BYOK_KEY_ENV_VARS`, `BLENDER_BIN`, `AETHER_BLENDER`, `COMFYUI_URL`, `OLLAMA_HOST`, `FORGE3D_API_URL`, `FORGE3D_API_KEY`, and `AETHER_LICENSE_*` variables are popped by default unless explicitly supplied.
- **Ephemeral ports & teardown**: Spawned `aether-host.exe`, `saas/server.mjs`, and `MockByokServer` instances bind `127.0.0.1:0` (ephemeral free ports) and shut down inside `finally` guards with `terminate`/`kill` fallback. Read-only (`0o444`) fixture trees are unflagged (`stat.S_IWRITE`) and deleted on context exit.
- **Protected workspace/user state**: Test runs never mutate a running `:8088` daemon, `%LOCALAPPDATA%\AetherEngine`, `saas/.data/`, `dist-release/`, `evidence/packaged-game/`, or `engine\Microsoft\`.
